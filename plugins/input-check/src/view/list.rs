//! All that was and was not tried, line by line.

use gpui::prelude::*;
use gpui::{div, px, BoxShadow, FontWeight, Stateful};

use super::shadow;
use crate::say::{self, Verdict};
use crate::state::{Device, State};
use crate::theme;

pub fn list(device: Device, state: &State) -> Stateful<gpui::Div> {
    let rows = say::rows(device, state).into_iter().enumerate();
    let rows = rows.map(|(n, row)| {
        div()
            .flex_none()
            .mx(px(20.))
            .py(px(8.))
            .min_h(px(46.))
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
    });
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
        .children(rows)
}
