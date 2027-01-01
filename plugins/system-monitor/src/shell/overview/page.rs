//! How the overview is drawn: its parts at the side, and beside them the computer as a whole or one of them.
use gpui::prelude::*;
use gpui::{
    div, px, relative, rems, AnyElement, Context, Div, FontWeight, Role, SharedString, Window,
};

use super::super::controls::Region;
use super::super::icons::{self, icon};
use super::super::view::{badge_of, words_of, PAGE};
use super::super::Shell;
use super::model::{Body, Drawn, Figure, Group, Row, Section, Sheet};
use super::sheets::{Home, Large, Wide};
use super::Place;
use crate::theme::{color, display, Palette};
use crate::words;

/// How wide the list of the parts is, in lengths of the text, with names and without.
const SIDE: [f32; 2] = [12.75, 3.3];
/// From this width of the window on they have their names.
const NAMED: f32 = 52.;
/// From this width on what is said stands in two columns.
const TWO: f32 = 40.;
/// So many lines of a table are shown until all are asked for.
const LINES: usize = 40;

/// What belongs together, with a line between it and the others.
const SIDES: [&[Section]; 3] = [
    &[
        Section::Processor,
        Section::Memory,
        Section::Card,
        Section::Display,
        Section::Storage,
    ],
    &[
        Section::System,
        Section::Board,
        Section::Network,
        Section::Devices,
    ],
    &[
        Section::Software,
        Section::Programs,
        Section::Drivers,
        Section::Codecs,
        Section::Sensors,
    ],
];

pub(super) fn accent(of: Section, colors: &Palette) -> u32 {
    match of {
        _ if colors.contrast => colors.text,
        Section::Processor => colors.of.processor,
        Section::Memory => colors.of.memory,
        Section::Card => colors.of.card,
        Section::Storage => colors.of.disk,
        Section::Network => colors.of.network,
        Section::Display if colors.dark => 0x9a9eff,
        Section::Display => 0x4a4fd8,
        _ => colors.text,
    }
}

fn large(size: f32) -> Div {
    div()
        .font(display())
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(rems(size))
        .line_height(relative(1.2))
}

/// What is thin and filled as far as it goes.
fn bar(share: f32, of: u32, colors: Palette) -> Div {
    div()
        .w_full()
        .h(rems(0.375))
        .rounded_full()
        .overflow_hidden()
        .bg(color(colors.fill))
        .when(colors.contrast, |d| {
            d.border_1().border_color(color(colors.edge))
        })
        .child(
            div()
                .h_full()
                .w(relative(share.clamp(0., 1.)))
                .min_w(px(3.))
                .rounded_full()
                .bg(color(of)),
        )
}

/// About how high a group is, in lines.
fn height(of: &Group) -> usize {
    2 + match &of.body {
        Body::Rows(rows) => rows.len(),
        Body::Names(all) => all.iter().map(|n| 1 + n.chars().count() / 40).sum(),
        Body::Table(_, rows) => rows.len(),
    }
}

impl Shell {
    pub(in super::super) fn overview_page(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_split = self.is_split(window);
        let wide = window.viewport_size().width / window.rem_size();
        let is_named = is_split && wide >= NAMED;
        let side = match (is_split, is_named) {
            (false, _) => 0.,
            (_, true) => SIDE[0] + 1.,
            (_, false) => SIDE[1] + 0.75,
        };
        let room = wide - 2. * PAGE - side;
        let list = self.overview_side(is_split, is_named, cx);
        let main = self.overview_main(room, cx);
        // Wider than that the eye loses the line.
        let main = div().w_full().max_w(rems(74.)).mx_auto().child(main);
        if !is_split {
            return div()
                .flex()
                .flex_col()
                .gap_3()
                .child(list)
                .child(main)
                .into_any_element();
        }
        div()
            .size_full()
            .pl(rems(PAGE))
            .flex()
            .gap(rems(if is_named { 1. } else { 0.75 }))
            .child(
                div()
                    .flex_none()
                    .w(rems(SIDE[usize::from(!is_named)]))
                    .h_full()
                    .pb_4()
                    .child(list),
            )
            .child(
                div()
                    .id("overview-main")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.page_scroll)
                    // The shadows of the cards are not cut off.
                    .pr(rems(PAGE))
                    .pb_4()
                    .pt(px(1.))
                    .child(main),
            )
            .into_any_element()
    }

    fn overview_side(&self, is_split: bool, is_named: bool, cx: &mut Context<Self>) -> AnyElement {
        let colors = self.colors();
        let line = || {
            div()
                .flex_none()
                .h(px(1.))
                .mx(rems(0.6))
                .my(rems(0.3))
                .bg(color(colors.line))
                .into_any_element()
        };
        let mut all = vec![self.overview_tab(Place::Home, is_named, cx)];
        for group in SIDES {
            all.extend(is_split.then(line));
            for of in group {
                all.push(self.overview_tab(Place::Of(*of), is_named, cx));
            }
        }
        all.extend(is_split.then(line));
        all.push(self.overview_tab(Place::Private, is_named, cx));
        self.ground()
            .id("overview-parts")
            .role(Role::TabList)
            .aria_label(words::SYS_GROUPS.text())
            .p(rems(0.375))
            .flex()
            .map(|d| match is_split {
                true => d
                    .max_h_full()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(self.overview.scroll()),
                false => d.flex_wrap(),
            })
            .children(all)
            .into_any_element()
    }

    fn overview_tab(&self, to: Place, is_named: bool, cx: &mut Context<Self>) -> AnyElement {
        let colors = self.colors();
        let is_shown = self.overview.at == to;
        let (key, name, (picture, tint)) = match to {
            Place::Home => (
                "home",
                words::SYS_SUMMARY,
                (icons::overview, (0x7f97ff, 0x4d4bd6)),
            ),
            Place::Of(of) => (of.key(), of.name(), of.picture()),
            Place::Private => (
                "private",
                words::SYS_PRIVATE,
                (icons::lock, (0xa9adb8, 0x6b707d)),
            ),
        };
        let name = name.text();
        let face = div()
            .w_full()
            .h(rems(2.))
            .flex()
            .items_center()
            .gap(rems(0.6))
            .px(rems(if is_named { 0.5 } else { 0.4 }))
            .rounded(rems(0.55))
            .map(|d| match is_shown {
                true => d
                    .bg(color(colors.chosen))
                    .text_color(color(colors.on_chosen))
                    .font_weight(FontWeight::SEMIBOLD),
                false => d.hover(|d| d.bg(color(colors.hover))),
            })
            .child(badge_of(picture, tint, 1.4))
            .when(is_named, |d| {
                d.child(div().flex_1().min_w_0().truncate().child(name.clone()))
            });
        let id = format!("overview-{key}");
        let (region, tip) = (Some(Region::Items), name.clone());
        self.pressable(
            id.into(),
            Role::Tab,
            name,
            region,
            cx,
            move |this, _, cx| this.select_overview(to, cx),
        )
        .aria_selected(is_shown)
        .flex_none()
        .when(!is_named, |d| {
            d.tooltip(self.tip(move || div().child(tip.clone()).into_any_element()))
        })
        .child(face)
        .into_any_element()
    }

    fn overview_main(&self, room: f32, cx: &mut Context<Self>) -> AnyElement {
        let overview = &self.overview;
        if overview.at == Place::Private {
            return self.overview_private(room, cx);
        }
        match (&overview.home, &overview.sheet) {
            (Some(home), _) => self.home_view(home, room, cx),
            (_, Some(sheet)) => self.sheet_view(sheet, room, cx),
            _ => {
                let has_failed =
                    overview.hardware.is_some() && overview.names.is_none() && !overview.reading;
                let word = match has_failed {
                    true => words::OVERVIEW_PRIVATE,
                    false => words::LOADING,
                };
                let retry = has_failed.then(|| {
                    let does = |this: &mut Shell, _: &mut Window, cx: &mut Context<Shell>| {
                        this.read_overview(cx)
                    };
                    let word = words::RETRY.text();
                    self.button("overview-retry", word, Region::Page, cx, does)
                });
                self.card()
                    .child(words_of("overview-loading", word.text()))
                    .children(retry)
                    .into_any_element()
            }
        }
    }

    /// The last word on what was done here.
    fn overview_word(&self) -> Option<AnyElement> {
        let word = self.overview.word.text();
        (!word.is_empty()).then(|| {
            div()
                .px(rems(0.4))
                .pb_2()
                .child(words_of("overview-word", word))
                .into_any_element()
        })
    }

    fn home_view(&self, home: &Home, room: f32, cx: &mut Context<Self>) -> AnyElement {
        let colors = self.colors();
        let refresh = self.tool_or_why(
            "overview-refresh",
            words::SYS_REFRESH.text(),
            icons::again,
            self.overview.reading.then(|| words::SYS_COLLECTING.text()),
            cx,
            |this, _, cx| this.read_overview(cx),
        );
        let face = div()
            .h(rems(2.))
            .px(rems(1.))
            .flex()
            .items_center()
            .gap(rems(0.45))
            .rounded_full()
            .bg(color(colors.chosen))
            .text_color(color(colors.on_chosen))
            .font_weight(FontWeight::SEMIBOLD)
            .hover(|d| d.opacity(0.88))
            .child(icon(icons::share, 1., color(colors.on_chosen)))
            .child(words::SYS_SHARE.text());
        let share = self
            .pressable(
                "overview-share".into(),
                Role::Button,
                words::SYS_SHARE.text(),
                Some(Region::Page),
                cx,
                |this, window, cx| this.open_share(window, cx),
            )
            .rounded_full()
            .flex_none()
            .child(face);
        let top = div()
            .flex()
            .flex_wrap()
            .items_end()
            .justify_between()
            .gap_3()
            .px(rems(0.4))
            .pt(rems(0.3))
            .pb(rems(1.))
            .child(
                div()
                    .min_w_0()
                    .child(self.overview_title(&home.title, 2.1))
                    .child(
                        div()
                            .pt(rems(0.2))
                            .text_size(rems(0.875))
                            .child(self.faint("overview-about", home.subtitle.clone())),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(refresh)
                    .child(share),
            );
        // Large numbers only where there is room for them.
        let size = if room >= 34. { 1. } else { 0.78 };
        let wide = [
            (Section::Processor, &home.processor),
            (Section::Card, &home.card),
        ];
        let wide = wide.map(|(of, said)| self.wide_card(of, said, size, cx));
        let small = [
            (Section::Memory, &home.memory),
            (Section::Storage, &home.storage),
            (Section::Display, &home.display),
        ];
        let small = small.map(|(of, said)| self.large_card(of, said, size, cx));
        let others = home.others.iter().enumerate().map(|(n, other)| {
            let (of, name, what, about) = other.clone();
            let label = [&*name, &*what, &*about].join(&words::SYS_COMMA.text());
            let face = div()
                .px(rems(0.75))
                .py(rems(0.5))
                .rounded(rems(0.7))
                .hover(|d| d.bg(color(colors.hover)))
                .child(div().text_xs().text_color(color(colors.faint)).child(name))
                .child(
                    div()
                        .text_size(rems(0.875))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(what),
                )
                .child(div().text_xs().text_color(color(colors.faint)).child(about));
            self.pressable(
                format!("home-other-{n}").into(),
                Role::Button,
                label.into(),
                Some(Region::Page),
                cx,
                move |this, _, cx| this.select_overview(Place::Of(of), cx),
            )
            .flex_1()
            .min_w(rems(9.5))
            .child(face)
        });
        let others = others.collect::<Vec<_>>();
        let line = || div().flex().flex_wrap().gap(rems(0.75));
        div()
            .child(top)
            .children(self.overview_word())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(rems(0.75))
                    .child(line().children(wide))
                    .child(line().children(small))
                    .child(
                        self.ground()
                            .rounded(rems(1.1))
                            // The others have room for the mark of the keyboard around them.
                            .mx(px(2.))
                            .p(rems(0.35))
                            .flex()
                            .flex_wrap()
                            .children(others),
                    ),
            )
            .into_any_element()
    }

    fn overview_title(&self, title: &SharedString, size: f32) -> impl IntoElement {
        large(size)
            .id("overview-title")
            .role(Role::Heading)
            .aria_level(1)
            .aria_label(title.clone())
            .child(title.clone())
    }

    /// One that leads to its own page.
    fn home_card(
        &self,
        of: Section,
        label: String,
        inside: Div,
        least: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = self.colors();
        let title = div()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color(accent(of, &colors)))
            .child(of.name().text());
        let face = self
            .ground()
            .rounded(rems(1.1))
            .size_full()
            .p(rems(1.15))
            .flex()
            .flex_col()
            .hover(|d| match colors.contrast {
                true => d.bg(color(colors.hover)),
                false => d.shadow_md(),
            })
            .child(title)
            .child(inside.flex_1());
        self.pressable(
            format!("home-{}", of.key()).into(),
            Role::Button,
            label.into(),
            Some(Region::Page),
            cx,
            move |this, _, cx| this.select_overview(Place::Of(of), cx),
        )
        .p_0()
        .rounded(rems(1.2))
        .flex_1()
        .min_w(rems(least))
        .child(face)
        .into_any_element()
    }

    fn wide_card(&self, of: Section, said: &Wide, size: f32, cx: &mut Context<Self>) -> AnyElement {
        let colors = self.colors();
        let faint = color(colors.faint);
        let figures = said.figures.iter().map(|figure| {
            let number = large(1.35 * size)
                .flex()
                .items_baseline()
                .gap(rems(0.2))
                .child(figure.number.clone())
                .child(div().text_size(rems(0.8)).child(figure.unit.clone()));
            let label = div()
                .text_xs()
                .text_color(faint)
                .child(figure.label.clone());
            div().flex_1().min_w_0().child(number).child(label)
        });
        let inside = div()
            .flex()
            .flex_col()
            .justify_between()
            .gap(rems(1.6 * size))
            .child(
                div()
                    .child(large(1.5 * size).pt(rems(0.25)).child(said.name.clone()))
                    .child(div().text_color(faint).child(said.about.clone())),
            )
            .child(div().flex().gap_2().children(figures));
        let comma = words::SYS_COMMA.text();
        let mut label = vec![of.name().text(), said.name.clone(), said.about.clone()];
        label.extend(said.figures.iter().map(told));
        self.home_card(of, label.join(&comma), inside, 17., cx)
    }

    fn large_card(
        &self,
        of: Section,
        said: &Large,
        size: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = self.colors();
        let faint = color(colors.faint);
        let number = large(2.9 * size)
            .flex()
            .items_baseline()
            .gap(rems(0.35))
            .line_height(relative(1.15))
            .child(said.number.clone())
            .child(
                div()
                    .text_size(rems(1.25 * size))
                    .text_color(faint)
                    .child(said.unit.clone()),
            );
        let bars = said.bars.iter().map(|(name, left, share, is_low)| {
            let tint = if *is_low {
                colors.danger
            } else {
                accent(of, &colors)
            };
            let line = div()
                .flex()
                .justify_between()
                .gap_2()
                .text_xs()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(name.clone()))
                .child(
                    div()
                        .text_color(match is_low {
                            true => color(colors.danger),
                            false => faint,
                        })
                        .when(*is_low, |d| d.font_weight(FontWeight::SEMIBOLD))
                        .child(left.clone()),
                );
            div()
                .flex()
                .flex_col()
                .gap(rems(0.3))
                .child(line)
                .child(bar(*share as f32, tint, colors))
        });
        let rows = said.rows.iter().map(|(name, what)| {
            div()
                .flex()
                .justify_between()
                .gap_2()
                .pt(rems(0.45))
                .border_t_1()
                .border_color(color(colors.line))
                .text_size(rems(0.78))
                .child(div().text_color(faint).child(name.clone()))
                .child(div().font_weight(FontWeight::SEMIBOLD).child(what.clone()))
        });
        let inside = div()
            .flex()
            .flex_col()
            .justify_between()
            .gap(rems(1.4 * size))
            .child(
                div()
                    .child(number)
                    .child(div().text_color(faint).child(said.about.clone())),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(rems(0.5))
                    .children(bars)
                    .children(rows),
            );
        let size = SharedString::from(format!("{} {}", said.number, said.unit));
        let mut label = vec![of.name().text(), size, said.about.clone()];
        for (name, left, ..) in &said.bars {
            label.push(format!("{name} {left}").into());
        }
        for (name, what) in &said.rows {
            label.push(format!("{name} {what}").into());
        }
        let comma = words::SYS_COMMA.text();
        self.home_card(of, label.join(&comma), inside, 11.2, cx)
    }

    fn sheet_view(&self, sheet: &Sheet, room: f32, cx: &mut Context<Self>) -> AnyElement {
        let colors = self.colors();
        let tint = match self.overview.at {
            Place::Of(of) => accent(of, &colors),
            _ => colors.text,
        };
        let copy = self.tool(
            "overview-copy",
            words::SYS_COPY_PAGE.text(),
            icons::copy,
            false,
            cx,
            |this, _, cx| this.copy_overview(cx),
        );
        let figures = sheet.figures.iter().enumerate().map(|(n, figure)| {
            let number = large(1.55)
                .flex()
                .items_baseline()
                .gap(rems(0.2))
                .when(n == 0, |d| d.text_color(color(tint)))
                .child(figure.number.clone())
                .child(
                    div()
                        .text_size(rems(0.8))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(color(colors.faint))
                        .child(figure.unit.clone()),
                );
            let label = div()
                .text_xs()
                .text_color(color(colors.faint))
                .child(figure.label.clone());
            div()
                .id(("figure", n))
                .role(Role::Label)
                .aria_label(told(figure))
                .pr(rems(1.5))
                .mr(rems(1.5))
                .when(n + 1 < sheet.figures.len(), |d| {
                    d.border_r_1().border_color(color(colors.line))
                })
                .child(label)
                .child(number)
        });
        let figures = figures.collect::<Vec<_>>();
        let has_figures = !figures.is_empty();
        let title = div()
            .flex()
            .items_start()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(self.overview_title(&sheet.title, 1.75))
                    .when(!sheet.subtitle.is_empty(), |d| {
                        d.child(
                            div()
                                .pt(rems(0.15))
                                .child(self.faint("overview-about", sheet.subtitle.clone())),
                        )
                    }),
            )
            .child(copy);
        let head = self
            .ground()
            .rounded(rems(1.1))
            .px(rems(1.3))
            .py(rems(1.15))
            .flex()
            .flex_col()
            .gap(rems(1.))
            .child(title)
            .when(has_figures, |d| {
                d.child(div().flex().flex_wrap().gap_y_2().children(figures))
            })
            .children(sheet.drawn.as_ref().map(|d| self.drawn_view(d, tint)));
        let note = sheet.note.as_ref().map(|note| {
            self.ground()
                .px(rems(1.))
                .py(rems(0.7))
                .flex()
                .items_center()
                .gap_2()
                .child(icon(icons::info, 1.2, color(tint)))
                .child(
                    div()
                        .flex_1()
                        .child(words_of("overview-note", note.clone())),
                )
        });
        let waits = (self.overview.inventory.is_none() && self.overview.reading).then(|| {
            div()
                .px(rems(0.4))
                .child(self.faint("overview-waits", words::SYS_COLLECTING.text()))
        });
        div()
            .flex()
            .flex_col()
            .gap(rems(0.75))
            .child(head)
            .children(self.overview_word())
            .children(note)
            .children(waits)
            .children(self.groups_view(&sheet.groups, room, cx))
            .into_any_element()
    }

    fn drawn_view(&self, of: &Drawn, tint: u32) -> AnyElement {
        let colors = self.colors();
        let soft = match colors.contrast {
            true => color(colors.card),
            false => color(tint).opacity(if colors.dark { 0.2 } else { 0.1 }),
        };
        match of {
            Drawn::Cores {
                fast,
                saving,
                cache,
            } => {
                let cells = |count: u32, size: f32| {
                    (0..count.min(64)).map(move |_| {
                        div()
                            .size(rems(size))
                            .rounded(rems(size * 0.25))
                            .bg(color(tint).opacity(if size > 1.3 { 1. } else { 0.55 }))
                    })
                };
                let of = |count: u32, size: f32, word: words::Word| {
                    div()
                        .flex()
                        .flex_col()
                        .gap(rems(0.35))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_end()
                                .min_h(rems(1.6))
                                .gap(rems(0.3))
                                .children(cells(count, size)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(color(colors.faint))
                                .child(word.with(&[&count.to_string()])),
                        )
                };
                div()
                    .flex()
                    .flex_wrap()
                    .items_end()
                    .gap(rems(1.5))
                    .child(of(*fast, 1.6, words::SYS_FAST_CORES))
                    .child(of(*saving, 1.1, words::SYS_SAVING_CORES))
                    .children(cache.clone().map(|cache| {
                        div()
                            .px(rems(0.8))
                            .py(rems(0.4))
                            .rounded(rems(0.6))
                            .bg(soft)
                            .child(cache)
                    }))
                    .into_any_element()
            }
            Drawn::Slots(all) => {
                let slots = all.iter().map(|(size, name)| {
                    let is_empty = size.is_none();
                    let size = size.clone();
                    div()
                        .flex_1()
                        .min_w(rems(7.5))
                        .px(rems(0.8))
                        .py(rems(0.55))
                        .rounded(rems(0.65))
                        .border_1()
                        .map(|d| match is_empty || colors.contrast {
                            true => d.border_dashed().border_color(color(colors.edge)),
                            false => d.border_color(gpui::transparent_black()).bg(soft),
                        })
                        .child(
                            large(1.05)
                                .when(is_empty, |d| d.text_color(color(colors.faint)))
                                .child(size.unwrap_or_else(|| words::SYS_SLOT_FREE.text())),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(color(colors.faint))
                                .child(name.clone()),
                        )
                });
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .children(slots)
                    .into_any_element()
            }
        }
    }

    /// Short ones in two columns as far as there is room, and tables below each other over all of it.
    fn groups_view(&self, groups: &[Group], room: f32, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        let mut columns: [(Vec<AnyElement>, usize); 2] = Default::default();
        let flush = |columns: &mut [(Vec<AnyElement>, usize); 2], out: &mut Vec<AnyElement>| {
            let [left, right] = std::mem::take(columns);
            if left.0.is_empty() {
                return;
            }
            let column = |all: Vec<AnyElement>| {
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(rems(0.75))
                    .children(all)
            };
            let has_two = room >= TWO;
            let line = div().flex().gap(rems(0.75)).child(column(left.0));
            let line = line.when(has_two, |d| d.child(column(right.0)));
            out.push(line.into_any_element());
        };
        for (n, group) in groups.iter().enumerate() {
            let view = self.group_view(n, group, cx);
            if matches!(group.body, Body::Table(..)) {
                flush(&mut columns, &mut out);
                out.push(view);
                continue;
            }
            let to = usize::from(room >= TWO && columns[1].1 < columns[0].1);
            columns[to].0.push(view);
            columns[to].1 += height(group);
        }
        flush(&mut columns, &mut out);
        out
    }

    fn group_view(&self, n: usize, group: &Group, cx: &mut Context<Self>) -> AnyElement {
        let colors = self.colors();
        let title = div()
            .id(("overview-group", n))
            .role(Role::Heading)
            .aria_level(2)
            .aria_label(group.title.clone())
            .px(rems(0.4))
            .pb(rems(0.35))
            .text_size(rems(0.78))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color(colors.faint))
            .child(group.title.clone());
        let ground = self.ground().px(rems(0.95));
        let inside = match &group.body {
            Body::Rows(rows) => {
                let rows = rows.iter().enumerate();
                let rows: Vec<_> = rows
                    .map(|(m, row)| self.value_row((n, m), row, cx))
                    .collect();
                ground.children(rows).into_any_element()
            }
            Body::Names(all) => {
                let names = all.iter().enumerate().map(|(m, name)| {
                    div()
                        .px(rems(0.55))
                        .py(rems(0.15))
                        .rounded(rems(0.45))
                        .bg(color(colors.fill))
                        .text_size(rems(0.78))
                        .child(words_of(format!("name-{n}-{m}"), name.clone()))
                });
                ground
                    .py(rems(0.75))
                    .flex()
                    .flex_wrap()
                    .gap(rems(0.4))
                    .children(names)
                    .into_any_element()
            }
            Body::Table(heads, rows) => self.table_view(n, heads, rows, cx),
        };
        div().child(title).child(inside).into_any_element()
    }

    fn value_row(&self, at: (usize, usize), row: &Row, cx: &mut Context<Self>) -> AnyElement {
        let colors = self.colors();
        let (n, m) = at;
        let is_explained = self.overview.explained.contains(&at);
        let what = match &row.why {
            None => div()
                .text_color(color(colors.faint))
                .child(words_of(format!("value-{n}-{m}"), row.text.clone()))
                .into_any_element(),
            Some(why) => {
                let face = div()
                    .flex()
                    .items_center()
                    .gap(rems(0.3))
                    .text_color(color(colors.faint))
                    .child(row.text.clone())
                    .child(icon(icons::info, 0.9, color(colors.faint)));
                let label = format!("{} {}", row.label, row.text);
                let region = Some(Region::Page);
                self.pressable(
                    format!("why-{n}-{m}").into(),
                    Role::Button,
                    label.into(),
                    region,
                    cx,
                    move |this, _, cx| {
                        let all = &mut this.overview.explained;
                        if !all.remove(&at) {
                            all.insert(at);
                        }
                        cx.notify();
                    },
                )
                .aria_description(why.clone())
                .child(face)
                .into_any_element()
            }
        };
        let why = row.why.as_ref().filter(|_| is_explained).map(|why| {
            div()
                .pb(rems(0.3))
                .text_xs()
                .text_color(color(colors.faint))
                .child(words_of(format!("reason-{n}-{m}"), why.clone()))
        });
        let bar = row.bar.map(|of| {
            let tint = match (of.is_low, self.overview.at) {
                (true, _) => colors.danger,
                (_, Place::Of(section)) => accent(section, &colors),
                _ => colors.text,
            };
            bar(of.share, tint, colors)
        });
        div()
            .py(rems(0.5))
            .when(m > 0, |d| d.border_t_1().border_color(color(colors.line)))
            .child(
                div()
                    .min_h(rems(1.35))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(rems(1.))
                    .child(
                        div()
                            .flex_none()
                            .max_w(relative(0.55))
                            .child(words_of(format!("label-{n}-{m}"), row.label.clone())),
                    )
                    .child(div().min_w_0().text_right().child(what)),
            )
            .children(bar.map(|bar| div().pt(rems(0.3)).pb(rems(0.15)).child(bar)))
            .children(why)
            .into_any_element()
    }

    fn table_view(
        &self,
        n: usize,
        heads: &[SharedString],
        rows: &[Vec<SharedString>],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = self.colors();
        let is_whole = self.overview.whole.contains(&n);
        let shown = if is_whole { rows.len() } else { LINES };
        let line = |m: Option<usize>, cells: &[SharedString]| {
            let cells = cells.iter().enumerate().map(|(c, cell)| {
                let name = match m {
                    Some(m) => format!("cell-{n}-{m}-{c}"),
                    None => format!("head-{n}-{c}"),
                };
                div()
                    .min_w_0()
                    .flex_1()
                    // What it is called needs the most room.
                    .when(c == 0, |d| d.flex_basis(relative(0.25)))
                    .when(c > 0 || m.is_none(), |d| d.text_color(color(colors.faint)))
                    .child(words_of(name, cell.clone()))
            });
            div()
                .flex()
                .gap(rems(1.))
                .py(rems(0.4))
                .when(m.is_some(), |d| {
                    d.border_t_1().border_color(color(colors.line))
                })
                .when(m.is_none(), |d| d.text_xs())
                .children(cells)
        };
        let lines = rows.iter().take(shown).enumerate();
        let lines: Vec<_> = lines.map(|(m, row)| line(Some(m), row)).collect();
        let more = (rows.len() > shown).then(|| {
            let word = words::SYS_SHOW_ALL.with(&[&rows.len().to_string()]);
            let name = format!("whole-{n}");
            let does = move |this: &mut Shell, _: &mut Window, cx: &mut Context<Shell>| {
                this.overview.whole.insert(n);
                cx.notify();
            };
            let button = self.button(name, word, Region::Page, cx, does);
            div().flex().justify_center().py(rems(0.6)).child(button)
        });
        self.ground()
            .px(rems(0.95))
            .child(line(None, heads))
            .children(lines)
            .children(more)
            .into_any_element()
    }

    /// What is never put into what is shared: it is only drawn.
    fn overview_private(&self, room: f32, cx: &mut Context<Self>) -> AnyElement {
        let again = self.button(
            "private-refresh",
            words::SYS_REFRESH.text(),
            Region::Page,
            cx,
            |this, _, cx| this.select_overview(Place::Private, cx),
        );
        let note = format!(
            "{}{}",
            words::SYS_PRIVATE_NOTE.text(),
            words::SYS_PRIVATE_MAY.text()
        );
        let head = self
            .ground()
            .rounded(rems(1.1))
            .px(rems(1.3))
            .py(rems(1.15))
            .flex()
            .flex_col()
            .gap(rems(0.5))
            .child(self.overview_title(&words::SYS_PRIVATE.text(), 1.75))
            .child(self.faint("overview-about", note.into()))
            .child(div().flex().child(again));
        let waits = self.overview.personal.is_none().then(|| {
            div()
                .px(rems(0.4))
                .child(self.faint("private-loading", words::LOADING.text()))
        });
        let mut sheet = Sheet::default();
        if let Some(rows) = &self.overview.personal {
            sheet.told(words::SYS_ONLY_HERE, rows);
        }
        div()
            .flex()
            .flex_col()
            .gap(rems(0.75))
            .child(head)
            .children(waits)
            .children(self.groups_view(&sheet.groups, room.min(TWO - 1.), cx))
            .into_any_element()
    }
}

fn told(figure: &Figure) -> SharedString {
    let text = format!("{} {} {}", figure.label, figure.number, figure.unit);
    text.trim_end().to_owned().into()
}
