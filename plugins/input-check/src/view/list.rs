//! All that was and was not tried, line by line.

use gpui::prelude::*;
use gpui::{div, px, BoxShadow, Div, FontWeight, Stateful};

use super::shadow;
use crate::say::{self, Verdict};
use crate::state::{Device, State};
use crate::theme;

/// The lines alone. `close` is for a narrow list with little room above and below.
pub fn rows(device: Device, state: &State, close: bool) -> impl Iterator<Item = Div> {
    let (side, above, high) = if close {
        (16., 3., 43.)
    } else {
        (20., 8., 46.)
    };
    let rows = say::rows(device, state).into_iter().enumerate();
    rows.map(move |(n, row)| {
        div()
            .flex_none()
            .mx(px(side))
            .py(px(above))
            .min_h(px(high))
            .flex()
            .items_center()
            .gap(px(12.))
            .when(n > 0, |d| d.border_t_1().border_color(theme::hair()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(row.name),
                    )
                    .when(!row.under.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(17.))
                                .text_color(theme::dim())
                                .child(row.under),
                        )
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(14.))
                    .text_color(match row.verdict {
                        Verdict::Works => theme::green(),
                        Verdict::Look => theme::orange(),
                        Verdict::Untried => theme::dim(),
                    })
                    .child(row.verdict.word()),
            )
    })
}

pub fn list(device: Device, state: &State) -> Stateful<Div> {
    let fall = BoxShadow {
        spread_radius: px(-14.),
        ..shadow(0., 14., 40., theme::shade())
    };
    let line = BoxShadow {
        spread_radius: px(0.5),
        ..shadow(0., 0., 0., theme::hair())
    };
    div()
        .id("rows")
        .w(px(540.))
        .max_h_full()
        .flex()
        .flex_col()
        .rounded(px(16.))
        .bg(theme::pop())
        .shadow(vec![fall, line])
        .overflow_y_scroll()
        .occlude()
        .children(rows(device, state, false))
}
