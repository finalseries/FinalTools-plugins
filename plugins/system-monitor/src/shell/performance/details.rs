//! What is chosen: its values with their reasons, how its curves are shown, and what is told of them in words.

use gpui::prelude::*;
use gpui::{div, rems, AnyElement, Context, FontWeight, Role, SharedString, Window};

use super::super::controls::{Kind, Region};
use super::super::values::spoken;
use super::super::view::words_of;
use super::super::Shell;
use crate::performance::items::{Fact, Key};
use crate::settings::{EACH, ITEMS, RANGE};
use crate::theme::color;
use crate::words;

impl Shell {
    pub(super) fn details_view(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = self.colors();
        let Some(item) = self.chosen_item() else {
            let reading = words_of("performance-reading", words::READING.text());
            return div().child(reading).into_any_element();
        };
        let model = &self.performance.model;
        let title = model.title(item);
        let heading = div()
            .id("performance-title")
            .role(Role::Heading)
            .aria_level(1)
            .aria_label(spoken(&title))
            .min_w_0()
            .flex_1()
            .child(
                self.in_full(&title)
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD),
            );
        // Of the sum it is said in its values that there is nothing to add.
        let is_gone = item.gone.is_some() && item.key != Key::Total;
        let gone = is_gone.then(|| {
            div()
                .px_2()
                .rounded_sm()
                .border_1()
                .border_color(color(colors.danger))
                .text_color(color(colors.danger))
                .font_weight(FontWeight::SEMIBOLD)
                .child(words_of("performance-gone", words::DEVICE_GONE.text()))
        });
        let copy = self.button(
            "performance-copy",
            words::COPY_ITEM.text(),
            Region::Page,
            cx,
            |this, _, _| this.copy_item(),
        );
        let word = &self.performance.word;
        let word = (!word.is_empty()).then(|| {
            let word = words_of("performance-word", word.clone());
            div().text_color(color(colors.faint)).child(word)
        });
        let facts = item.facts.iter().enumerate();
        let facts: Vec<_> = facts
            .map(|(n, fact)| self.fact_view(format!("fact-{n}"), fact))
            .collect();
        let lost = matches!(item.key, Key::Disk(_)) && !model.lost().is_empty();
        let lost = lost.then(|| {
            let lost = model.lost().iter().enumerate();
            let lost = lost.map(|(n, fact)| self.fact_view(format!("lost-{n}"), fact));
            let title = words_of("performance-lost", words::VOLUME_LOST.text());
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                .children(lost.collect::<Vec<_>>())
        });
        let has_curves = item.key != Key::Battery;
        let is_processors = item.key == Key::Processors;
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(heading)
                    .child(copy),
            )
            .children(gone)
            .children(word)
            .child(div().flex().flex_col().gap_1().children(facts))
            .children(lost)
            .when(has_curves, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_x_4()
                        .gap_y_1()
                        .child(self.choices_view(RANGE, cx))
                        .when(is_processors, |d| d.child(self.choices_view(EACH, cx))),
                )
                .children(self.curves_view(item, window, cx))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .text_xs()
                        .text_color(color(colors.faint))
                        .child(words_of("curves-how", words::HOW_TO_READ.text()))
                        .child(words_of("curves-live", words::CURVE_LIVES.text())),
                )
            })
            .into_any_element()
    }

    fn fact_view(&self, id: String, fact: &Fact) -> AnyElement {
        let faint = color(self.colors().faint);
        let mut said = words::IS
            .with(&[&fact.name, &spoken(&fact.cell)])
            .to_string();
        if let Some(what) = fact.what {
            said = format!("{said} {}", what.text());
        }
        div()
            .id(SharedString::from(id))
            .role(Role::Label)
            // Of a label this is the name.
            .aria_value(said)
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x_2()
                    .child(
                        div()
                            .w(rems(8.))
                            .flex_none()
                            .text_color(faint)
                            .child(fact.name.clone()),
                    )
                    .child(self.in_full(&fact.cell).flex_1().min_w(rems(12.))),
            )
            .children(fact.what.map(|what| {
                let what = div().text_xs().text_color(faint).child(what.text());
                what.max_w(rems(44.))
            }))
            .into_any_element()
    }

    /// The same setting as on the page of settings, where it is needed (SM-REQ-629).
    fn choices_view(&self, item: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let of = &ITEMS[item];
        let value = self.settings.value(item);
        let choices = of.choices.iter().enumerate().map(|(n, choice)| {
            let name = format!("here-{}-{n}", of.key);
            let kind = Kind::Choice(n == value);
            let region = Some(Region::Page);
            self.control(
                name,
                choice.name.text(),
                kind,
                region,
                cx,
                move |this, _, cx| {
                    this.show_curves_by(item, n, cx);
                },
            )
            .aria_position_in_set(n)
        });
        let choices: Vec<_> = choices.collect();
        let name = of.name.text();
        div()
            .id(SharedString::from(format!("here-{}", of.key)))
            .role(Role::RadioGroup)
            .aria_label(name.clone())
            .aria_size_of_set(of.choices.len())
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .child(div().text_color(color(self.colors().faint)).child(name))
            .children(choices)
    }
}
