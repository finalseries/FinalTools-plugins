//! What is chosen: what it is, its numbers with their reasons, how its curves are shown, which programs do the most of it, and
//! what never changes of it.

use gpui::prelude::*;
use gpui::{
    div, relative, rems, AnyElement, Context, FontWeight, Role, SharedString, Stateful, Window,
};

use super::super::controls::{faced, together, Kind, Region};
use super::super::icons;
use super::super::values::{full, spoken};
use super::super::view::words_of;
use super::super::Shell;
use super::curves::of_class;
use crate::performance::items::{Fact, Item, Key, Place};
use crate::performance::most::{self, field_of, most};
use crate::performance::units::apart;
use crate::performance::View;
use crate::processes::field::{Cell, Field, Part, State};
use crate::settings::{EACH, ITEMS, RANGE};
use crate::theme::{color, display};
use crate::words;

/// A number, what it is counted in, and what is said behind it. None where there is no value.
fn number_of(cell: &Cell) -> Option<(SharedString, SharedString)> {
    let [Part::Own(text), more @ ..] = &cell[..] else {
        return None;
    };
    let (number, unit) = apart(text);
    let more = spoken(&more.to_vec());
    Some((number, format!("{unit}{more}").into()))
}

fn state_of(cell: &Cell) -> Option<State> {
    match cell[..] {
        [Part::State(state)] => Some(state),
        _ => None,
    }
}

impl Shell {
    pub(super) fn details_view(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = self.colors();
        let Some(item) = self.chosen_item() else {
            let reading = words_of("performance-reading", words::READING.text());
            return div().child(reading).into_any_element();
        };
        let faint = color(colors.faint);
        // Of the sum it is said in its values that there is nothing to add.
        let is_gone = item.gone.is_some() && item.key != Key::Total;
        let gone = is_gone.then(|| {
            let gone = words_of("performance-gone", words::DEVICE_GONE.text());
            div()
                .text_color(color(colors.danger))
                .font_weight(FontWeight::SEMIBOLD)
                .child(gone)
        });
        let stopped = self.performance.stopped.as_ref().map(|(_, at)| {
            let at = super::time_of(*at);
            let word = words::PERFORMANCE_PAUSED.with(&[&at]);
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(words_of("performance-stopped", word))
        });
        let word = &self.performance.word;
        let word = (!word.is_empty()).then(|| {
            let word = words_of("performance-word", word.clone());
            div().text_color(faint).child(word)
        });
        let has_curves = item.key != Key::Battery;
        let is_card = matches!(item.key, Key::Card(_));
        let which = match &item.key {
            Key::Processors => Some(self.choices_view(EACH, false, cx).into_any_element()),
            Key::Card(_) => self.engines_view(item, cx),
            // What the first curve is of is not told by the number above it where that is something else.
            _ => None,
        };
        div()
            .flex()
            .flex_col()
            .gap(rems(0.7))
            .child(self.header_view(item, has_curves, cx))
            .children(gone)
            .children(stopped)
            .children(word)
            .child(self.numbers_of(item))
            .children(which)
            .when(has_curves, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(rems(0.6))
                        .children(self.curves_view(item, window, cx)),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .gap_x(rems(1.8))
                    .gap_y(rems(0.9))
                    .pt(rems(0.75))
                    .border_t_1()
                    .border_color(color(colors.line))
                    .children(self.most_view(item, cx))
                    .children(self.rest_view(item)),
            )
            .when(has_curves || is_card, |d| {
                d.child(self.explained_view(item, cx))
            })
            .into_any_element()
    }

    /// What it is and what it is called, and what can be done with all of it.
    fn header_view(
        &self,
        item: &Item,
        has_curves: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let colors = self.colors();
        let faint = color(colors.faint);
        let face = &item.face;
        let mut said = vec![spoken(&face.title)];
        said.extend(face.side.as_ref().map(ToString::to_string));
        said.extend((!face.model.is_empty()).then(|| spoken(&face.model)));
        let side = face.side.clone().map(|side| {
            div()
                .flex_none()
                .text_size(rems(0.9375))
                .font_weight(FontWeight::MEDIUM)
                .text_color(faint)
                .child(side)
        });
        let title = div()
            .flex()
            .flex_wrap()
            .items_baseline()
            .gap_x(rems(0.45))
            .font(display())
            .font_weight(FontWeight::BOLD)
            .text_size(rems(1.3125))
            .line_height(rems(1.65))
            .child(full(&face.title, colors))
            .children(side);
        let heading = div()
            .id("performance-title")
            .role(Role::Heading)
            .aria_level(1)
            .aria_label(said.join(&words::AND.text()))
            .min_w(rems(9.))
            .flex_1()
            .child(title)
            .child(full(&face.model, colors).text_color(faint));
        let is_stopped = self.performance.stopped.is_some();
        let (label, picture) = match is_stopped {
            true => (words::GO_ON, icons::play),
            false => (words::PAUSE, icons::pause),
        };
        let copy = self.tool(
            "performance-copy",
            words::COPY_ITEM.text(),
            icons::copy,
            false,
            cx,
            |this, _, _| this.copy_item(),
        );
        let stop = self.tool(
            "performance-stop",
            label.text(),
            picture,
            is_stopped,
            cx,
            |this, _, cx| this.stop_or_go_on(cx),
        );
        div()
            .flex()
            .flex_wrap()
            .items_start()
            .justify_between()
            .gap_2()
            .child(heading)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(rems(0.2))
                    .child(copy)
                    .child(stop)
                    .when(has_curves, |d| {
                        d.child(
                            div()
                                .pl(rems(0.3))
                                .child(self.choices_view(RANGE, true, cx)),
                        )
                    }),
            )
    }

    /// The one number that says the most in large, and those beside it.
    fn numbers_of(&self, item: &Item) -> AnyElement {
        let colors = self.colors();
        let faint = color(colors.faint);
        let own = color(of_class(item.class(), colors.of));
        let is = |place: Place| move |fact: &(usize, &Fact)| fact.1.place == place;
        let facts = || item.facts.iter().enumerate();
        let first = facts().find(is(Place::First));
        let why = first.and_then(|(_, fact)| state_of(&fact.cell));
        let mut others: Vec<_> = facts().filter(is(Place::Main)).collect();
        // What goes for all of them is said once.
        if why.is_some() && others.iter().all(|(_, f)| state_of(&f.cell) == why) {
            others.clear();
        }
        let first = first.map(|(n, fact)| {
            let shown = match number_of(&fact.cell) {
                Some((number, unit)) => div()
                    .flex()
                    .items_baseline()
                    .gap(rems(0.2))
                    .whitespace_nowrap()
                    .child(
                        div()
                            .font(display())
                            .font_weight(FontWeight::BOLD)
                            .text_size(rems(2.5))
                            .line_height(rems(2.7))
                            .text_color(own)
                            .child(number),
                    )
                    .child(
                        div()
                            .text_base()
                            .relative()
                            .bottom(rems(0.1))
                            .text_color(faint)
                            .child(unit),
                    ),
                None => div()
                    .py(rems(0.4))
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .children(why.map(State::whole)),
            };
            self.fact(n, fact)
                .pr(rems(1.25))
                .child(div().text_xs().text_color(faint).child(fact.name.clone()))
                .child(shown)
        });
        let others = others.into_iter().map(|(n, fact)| {
            let shown = match number_of(&fact.cell) {
                Some((number, unit)) => div()
                    .flex()
                    .items_baseline()
                    .gap(rems(0.2))
                    .whitespace_nowrap()
                    .child(
                        div()
                            .font(display())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(rems(1.25))
                            .line_height(rems(1.65))
                            .child(number),
                    )
                    .child(
                        div()
                            .text_xs()
                            .relative()
                            .bottom(rems(0.12))
                            .text_color(faint)
                            .child(unit),
                    ),
                None => div()
                    .line_height(rems(1.65))
                    .text_color(faint)
                    .children(state_of(&fact.cell).map(State::text)),
            };
            self.fact(n, fact)
                .px(rems(1.1))
                .border_l_1()
                .border_color(color(colors.line))
                .child(div().text_xs().text_color(faint).child(fact.name.clone()))
                .child(shown)
        });
        let others: Vec<_> = others.collect();
        div()
            .flex()
            .flex_wrap()
            .items_end()
            .gap_y(rems(0.4))
            .children(first)
            .children(others)
            .into_any_element()
    }

    /// Something with a name and a value, which a screen reader says as one. What there is to know about it is beside it.
    fn fact(&self, n: usize, fact: &Fact) -> Stateful<gpui::Div> {
        let mut said = words::IS
            .with(&[&fact.name, &spoken(&fact.cell)])
            .to_string();
        if let Some(what) = fact.what {
            said = format!("{said} {}", what.text());
        }
        let why = state_of(&fact.cell).filter(|s| *s != State::Reading);
        let told = [why.map(State::whole), fact.what.map(|w| w.text())];
        let told: Vec<SharedString> = told.into_iter().flatten().collect();
        div()
            .id(SharedString::from(format!("fact-{n}")))
            .role(Role::Label)
            // Of a label this is the name.
            .aria_value(said)
            .when(!told.is_empty(), |d| {
                d.tooltip(self.tip(move || {
                    let lines = told.clone().into_iter().map(|line| div().child(line));
                    div().children(lines).into_any_element()
                }))
            })
    }

    /// Of a card: the busiest of its engines, one of them, or all beside each other.
    fn engines_view(&self, item: &Item, cx: &mut Context<Self>) -> Option<AnyElement> {
        let colors = self.colors();
        let view = self.view();
        let of = |place: Place| item.facts.iter().find(move |f| f.place == place);
        let value = |fact: &Fact| match state_of(&fact.cell) {
            Some(_) => SharedString::default(),
            None => spoken(&fact.cell).into(),
        };
        let engines = item.facts.iter().filter_map(|fact| match fact.place {
            Place::Engine(engine) => Some((fact.name.clone(), value(fact), View::Engine(engine))),
            _ => None,
        });
        let engines: Vec<_> = engines.collect();
        if engines.is_empty() {
            return None;
        }
        let busiest = of(Place::First).map(value).unwrap_or_default();
        let mut all = vec![(words::ENGINE_BUSIEST.text(), busiest, View::Whole)];
        all.extend(engines);
        all.push((
            words::ENGINES_ALL.text(),
            SharedString::default(),
            View::Each,
        ));
        let count = all.len();
        let own = color(of_class(item.class(), colors.filled));
        let buttons = all.into_iter().enumerate().map(|(n, (name, value, to))| {
            let is_on = to == view;
            let label = match value.is_empty() {
                true => name.clone(),
                false => words::IS.with(&[&name, &value]),
            };
            let (text, small) = match is_on {
                true => (color(colors.on_chosen), color(colors.on_chosen)),
                false => (color(colors.text), color(colors.faint)),
            };
            let face = div()
                .flex()
                .gap(rems(0.35))
                .px(rems(0.7))
                .py(rems(0.2))
                .rounded_full()
                .whitespace_nowrap()
                .text_color(small)
                .map(|d| match is_on {
                    true => d.bg(own),
                    false => d.hover(|d| d.bg(color(colors.hover))),
                })
                .when(colors.contrast, |d| {
                    d.border_1().border_color(color(colors.edge))
                })
                .child(name)
                .when(!value.is_empty(), |d| {
                    d.child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(text)
                            .child(value),
                    )
                });
            let name = format!("engine-{n}").into();
            let region = Some(Region::Page);
            self.pressable(
                name,
                Role::RadioButton,
                label,
                region,
                cx,
                move |this, _, cx| {
                    this.show_engines(to, cx);
                },
            )
            .rounded_full()
            .aria_toggled(is_on.into())
            .aria_position_in_set(n)
            .child(face)
        });
        let buttons: Vec<_> = buttons.collect();
        Some(
            div()
                .id("engines")
                .role(Role::RadioGroup)
                .aria_label(words::ENGINES.text())
                .aria_size_of_set(count)
                .flex()
                .flex_wrap()
                .children(buttons)
                .into_any_element(),
        )
    }

    /// The programs that do the most of it. One press shows all of them in that order.
    fn most_view(&self, item: &Item, cx: &mut Context<Self>) -> Option<AnyElement> {
        let snapshot = self.performance.programs.as_ref()?;
        let field = field_of(item, item.card, snapshot.cards.len())?;
        let colors = self.colors();
        let faint = color(colors.faint);
        let note = match (&item.key, field) {
            (Key::Disk(_), _) => Some(words::MOST_OF_DISKS),
            (Key::Total | Key::Network(..), _) => Some(words::MOST_OF_NETWORKS),
            (_, Field::OfCard(_)) => Some(words::MOST_OF_CARD),
            _ => None,
        };
        let title = self
            .small_title(words::MOST.text())
            .children(note.map(|note| {
                div()
                    .font_weight(FontWeight::NORMAL)
                    .text_color(faint)
                    .child(note.text())
            }));
        let shade = color(of_class(item.class(), colors.of));
        let all = most(snapshot, field);
        let whole = all.first().map_or(1., |m| m.amount);
        let rows = all.iter().enumerate().map(|(n, one)| {
            let (name, _) = one.entry.title();
            let amount = most::text(field, one.amount);
            let said = words::IS.with(&[&name.spoken(), &amount]);
            let bar = div()
                .h(rems(0.19))
                .rounded_full()
                .bg(shade)
                .w(relative((one.amount / whole).clamp(0.01, 1.) as f32));
            let row = div()
                .w_full()
                .flex()
                .items_center()
                .gap(rems(0.55))
                .px(rems(0.4))
                .py(rems(0.2))
                .rounded(rems(0.5))
                .hover(|d| d.bg(color(colors.hover)))
                .child(self.face(&one.entry, 1.4, colors))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(div().flex_1().min_w_0().flex().children(self.in_line(
                                    &vec![Part::Outside(name.clone())],
                                    true,
                                    colors,
                                )))
                                .child(
                                    div()
                                        .flex_none()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(amount),
                                ),
                        )
                        .child(bar),
                );
            let what = words::MOST_WHAT.text();
            let region = Some(Region::Page);
            self.pressable(
                format!("most-{n}").into(),
                Role::Button,
                said,
                region,
                cx,
                move |this, window, cx| this.go_to_those_with_most(field, window, cx),
            )
            .aria_description(what.clone())
            .tooltip(self.tip(move || div().child(what.clone()).into_any_element()))
            .w_full()
            .mx(rems(-0.45))
            .child(row)
        });
        let rows: Vec<_> = rows.collect();
        let none = rows.is_empty().then(|| {
            let none = words_of("performance-most-none", words::MOST_NONE.text());
            div().text_color(faint).child(none)
        });
        Some(
            div()
                .flex_1()
                .min_w(rems(14.))
                .flex()
                .flex_col()
                .child(title)
                .children(rows)
                .children(none)
                .into_any_element(),
        )
    }

    fn small_title(&self, title: SharedString) -> gpui::Div {
        div()
            .flex()
            .gap(rems(0.45))
            .pb(rems(0.25))
            .text_xs()
            .font_weight(FontWeight::SEMIBOLD)
            .child(title)
    }

    /// The names on the left and the values on the right.
    fn rest_view(&self, item: &Item) -> Option<AnyElement> {
        let facts = item.facts.iter().enumerate();
        let facts = facts.filter(|(_, fact)| fact.place == Place::Rest);
        let row = |id: Option<usize>, fact: &Fact| {
            let row = match id {
                Some(n) => self.fact(n, fact),
                None => self.fact(1000, fact),
            };
            row.flex()
                .flex_wrap()
                .justify_between()
                .gap_x(rems(0.9))
                .child(
                    div()
                        .flex_none()
                        .max_w_full()
                        .text_color(color(self.colors().faint))
                        .child(fact.name.clone()),
                )
                .child(self.in_full(&fact.cell).justify_end())
        };
        let mut rows: Vec<_> = facts.map(|(n, fact)| row(Some(n), fact)).collect();
        let lost = self.performance.seen().lost();
        if matches!(item.key, Key::Disk(_)) && !lost.is_empty() {
            let title = words_of("performance-lost", words::VOLUME_LOST.text());
            rows.push(
                div()
                    .id("lost")
                    .pt(rems(0.3))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            );
            let count = item.facts.len();
            let lost = lost.iter().enumerate();
            rows.extend(lost.map(|(n, fact)| row(Some(count + n), fact)));
        }
        (!rows.is_empty()).then(|| {
            div()
                .flex_1()
                .min_w(rems(14.))
                .flex()
                .flex_col()
                .gap(rems(0.25))
                .child(self.small_title(words::SPECIFICATIONS.text()))
                .children(rows)
                .into_any_element()
        })
    }

    /// How the numbers come about, for whoever asks.
    fn explained_view(&self, item: &Item, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors();
        let is_open = self.performance.is_explained;
        let label = words::NUMBERS_WHAT.text();
        let sign = if is_open {
            icons::opened
        } else {
            icons::closed
        };
        let face = faced(label.clone(), Kind::Tab(false), colors)
            .px(rems(0.4))
            .text_xs()
            .text_color(color(colors.faint))
            .child(icons::icon(sign, 0.6, color(colors.faint)));
        let button = self
            .pressable(
                "performance-explained".into(),
                Role::Button,
                label,
                Some(Region::Page),
                cx,
                |this, _, cx| this.explain_or_not(cx),
            )
            .aria_expanded(is_open)
            .child(face);
        let mut lines: Vec<SharedString> = Vec::new();
        if is_open {
            let whats = item.facts.iter().filter_map(|fact| fact.what);
            lines.extend(whats.map(|what| what.text()));
            lines.extend([words::HOW_TO_READ.text(), words::CURVE_LIVES.text()]);
        }
        let lines = lines.into_iter().enumerate();
        let lines = lines.map(|(n, line)| div().child(words_of(format!("explained-{n}"), line)));
        div()
            .flex()
            .flex_col()
            .items_start()
            .ml(rems(-0.45))
            .child(button)
            .child(
                div()
                    .pl(rems(0.45))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .text_xs()
                    .text_color(color(colors.faint))
                    .children(lines),
            )
    }

    /// The same setting as on the page of settings, where it is needed (SM-REQ-629).
    fn choices_view(
        &self,
        item: usize,
        is_short: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let of = &ITEMS[item];
        let value = self.settings.value(item);
        let short = [words::RANGE_1_SHORT, words::RANGE_10_SHORT];
        let choices = of.choices.iter().enumerate().map(|(n, choice)| {
            let name = format!("here-{}-{n}", of.key);
            let kind = Kind::Choice(n == value);
            let label = if is_short { short[n] } else { choice.name };
            let region = Some(Region::Page);
            self.control(name, label.text(), kind, region, cx, move |this, _, cx| {
                this.show_curves_by(item, n, cx);
            })
            .aria_position_in_set(n)
        });
        let choices: Vec<_> = choices.collect();
        let group = together(self.colors())
            .id(SharedString::from(format!("here-{}", of.key)))
            .role(Role::RadioGroup)
            .aria_label(of.name.text())
            .aria_size_of_set(of.choices.len())
            .children(choices);
        // As wide as what is in it.
        div().flex().child(group)
    }
}
