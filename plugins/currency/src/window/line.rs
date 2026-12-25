//! Lines of rates, large under the answer and small in the list.

use gpui::{
    canvas, fill, linear_color_stop, linear_gradient, point, px, size, Background, Bounds, Canvas,
    Path, PathBuilder, Pixels, Point, Window,
};

use super::theme;

/// Room above and below the line, for its own width and the dot.
const EDGE: f32 = 8.;

/// Where each rate is in `bounds`, the first and the last at its sides, the lowest and the highest at its ends.
pub fn places(rates: &[f64], bounds: Bounds<Pixels>, edge: f32) -> Vec<Point<Pixels>> {
    let low = rates.iter().copied().fold(f64::INFINITY, f64::min);
    let high = rates.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let (wide, tall) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let place = |(i, rate): (usize, &f64)| {
        let along = i as f32 / (rates.len().max(2) - 1) as f32;
        // One that never changed goes through the middle.
        let up = match high > low {
            true => ((rate - low) / (high - low)) as f32,
            false => 0.5,
        };
        let down = edge + (1. - up) * (tall - 2. * edge);
        bounds.origin + point(px(along * wide), px(down))
    };
    rates.iter().enumerate().map(place).collect()
}

fn stroke(points: &[Point<Pixels>], wide: f32) -> Option<Path> {
    let mut line = PathBuilder::stroke(px(wide));
    line.move_to(*points.first()?);
    points[1..].iter().for_each(|p| line.line_to(*p));
    line.build().ok()
}

/// One for a row of the list.
pub fn small(rates: Vec<f64>) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            if rates.len() > 1 {
                if let Some(line) = stroke(&places(&rates, bounds, 2.), 1.5) {
                    window.paint_path(line, theme::faint());
                }
            }
        },
    )
}

/// The one under the answer, with a broken line at `mean` and a mark at the rate the pointer is on. `at` hears where it
/// was drawn.
pub fn large(
    rates: Vec<f64>,
    mean: f64,
    marked: Option<usize>,
    at: impl FnOnce(Bounds<Pixels>, &mut gpui::App) + 'static,
) -> Canvas<()> {
    canvas(
        move |bounds, _, cx| at(bounds, cx),
        move |bounds, (), window, _| {
            if rates.len() > 1 {
                paint(&rates, mean, marked, bounds, window);
            }
        },
    )
}

fn paint(
    rates: &[f64],
    mean: f64,
    marked: Option<usize>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
) {
    let points = places(rates, bounds, EDGE);
    let mut under = PathBuilder::fill();
    under.move_to(point(bounds.left(), bounds.bottom()));
    points.iter().for_each(|p| under.line_to(*p));
    under.line_to(point(bounds.right(), bounds.bottom()));
    under.close();
    if let Ok(under) = under.build() {
        let accent = theme::accent();
        let shade: Background = linear_gradient(
            180.,
            linear_color_stop(accent.opacity(0.22), 0.),
            linear_color_stop(accent.opacity(0.02), 1.),
        );
        window.paint_path(under, shade);
    }
    // Its place among the rates is found as theirs is.
    let low = rates.iter().copied().fold(f64::INFINITY, f64::min);
    let high = rates.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let middle = places(&[low, mean, high], bounds, EDGE)[1].y;
    let mut x = bounds.left();
    while x < bounds.right() {
        let part = Bounds::new(point(x, middle), size(px(5.), px(1.)));
        window.paint_quad(fill(part, theme::faint().opacity(0.6)));
        x += px(10.);
    }
    if let Some(line) = stroke(&points, 2.) {
        window.paint_path(line, theme::accent());
    }
    let place = points[marked.unwrap_or(points.len() - 1).min(points.len() - 1)];
    if marked.is_some() {
        let top = point(place.x, bounds.top());
        let line = Bounds::new(top, size(px(1.), bounds.size.height));
        window.paint_quad(fill(line, theme::faint()));
    }
    let dot = Bounds::centered_at(place, size(px(9.), px(9.)));
    window.paint_quad(fill(dot, theme::accent()).corner_radii(px(4.5)));
}

/// Which of `count` rates the pointer is nearest to.
pub fn nearest(count: usize, bounds: Bounds<Pixels>, x: Pixels) -> usize {
    let along = f32::from(x - bounds.left()) / f32::from(bounds.size.width).max(1.);
    let last = count.saturating_sub(1);
    ((along.clamp(0., 1.) * last as f32).round() as usize).min(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rates_fill_the_place_and_are_found_again() {
        let bounds = Bounds::new(point(px(10.), px(20.)), size(px(300.), px(100.)));
        let at = places(&[1., 3., 2.], bounds, 5.);
        assert_eq!(at[0], point(px(10.), px(115.)));
        assert_eq!(at[1], point(px(160.), px(25.)));
        assert_eq!(at[2], point(px(310.), px(70.)));
        assert_eq!(places(&[7., 7.], bounds, 5.)[1].y, px(70.));
        for (i, at) in at.iter().enumerate() {
            assert_eq!(nearest(3, bounds, at.x + px(9.)), i);
        }
        assert_eq!(nearest(3, bounds, px(-50.)), 0);
        assert_eq!(nearest(0, bounds, px(50.)), 0);
    }
}
