//! Where the monitors are, from the one the person looks at: two of one kind have the same name, and some have none.

use lang::{tr, trf};

/// Where a monitor is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Place {
    /// The only one: there is nothing to tell it from.
    #[default]
    Alone,
    /// The one the person looks at.
    Here,
    /// On this side of that one, and which it is of several there.
    There(Side, Option<usize>),
    /// It is not known from where to look: which it is of all.
    Any(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// In the same place: it shows the same.
    Mirror,
    Left,
    Right,
    Above,
    Below,
}

impl Place {
    /// In words. None for the only one.
    pub fn text(self) -> String {
        let (side, number) = match self {
            Place::Alone => return String::new(),
            Place::Here => return tr!("此屏幕", "This Display").into(),
            Place::Any(number) => return trf!("屏幕 {number}", "Display {number}"),
            Place::There(side, number) => (side, number),
        };
        let side = match side {
            Side::Mirror => tr!("镜像屏幕", "Mirrored Display"),
            Side::Left => tr!("左侧屏幕", "Left Display"),
            Side::Right => tr!("右侧屏幕", "Right Display"),
            Side::Above => tr!("上方屏幕", "Upper Display"),
            Side::Below => tr!("下方屏幕", "Lower Display"),
        };
        match number {
            Some(number) => format!("{side} {number}"),
            None => side.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Area {
    /// Twice the way from the middle of `from` to the middle of this one.
    fn away(&self, from: &Area) -> (i64, i64) {
        let sum = |a: i32, b: i32| i64::from(a) + i64::from(b);
        (
            sum(self.left, self.right) - sum(from.left, from.right),
            sum(self.top, self.bottom) - sum(from.top, from.bottom),
        )
    }
}

/// The monitors in the order they are shown, by their index, each with its place: number `here` first,
/// then the nearest to it, which is at `from`. With no
/// `here`, the one the person looks at is none of these, and none is called so.
pub fn named(areas: &[Area], here: Option<usize>, from: &Area) -> Vec<(usize, Place)> {
    if here.is_some() && areas.len() == 1 {
        return vec![(0, Place::Alone)];
    }
    let mut others: Vec<usize> = (0..areas.len()).filter(|i| Some(*i) != here).collect();
    others.sort_by_key(|i| {
        let (x, y) = areas[*i].away(from);
        (x.abs() + y.abs(), x, y)
    });
    let sides: Vec<Side> = others.iter().map(|i| side(areas[*i].away(from))).collect();
    let mut all = Vec::from_iter(here.map(|here| (here, Place::Here)));
    for (at, (i, side)) in others.iter().zip(&sides).enumerate() {
        let same = |sides: &[Side]| sides.iter().filter(|s| *s == side).count();
        let number = (same(&sides) > 1).then(|| same(&sides[..=at]));
        all.push((*i, Place::There(*side, number)));
    }
    all
}

fn side((x, y): (i64, i64)) -> Side {
    match (x, y) {
        (0, 0) => Side::Mirror,
        _ if x.abs() >= y.abs() && x < 0 => Side::Left,
        _ if x.abs() >= y.abs() => Side::Right,
        _ if y < 0 => Side::Above,
        _ => Side::Below,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: i32, y: i32) -> Area {
        Area {
            left: x,
            top: y,
            right: x + 1920,
            bottom: y + 1080,
        }
    }

    fn names(areas: &[Area], here: usize) -> Vec<(usize, String)> {
        said(named(areas, Some(here), &areas[here]))
    }

    fn said(places: Vec<(usize, Place)>) -> Vec<(usize, String)> {
        let said = |(i, place): (usize, Place)| (i, place.text());
        places.into_iter().map(said).collect()
    }

    #[test]
    fn a_monitor_is_called_by_where_it_is() {
        let own = |list: &[(usize, &str)]| -> Vec<(usize, String)> {
            list.iter().map(|(i, n)| (*i, n.to_string())).collect()
        };
        assert_eq!(names(&[at(0, 0)], 0), own(&[(0, "")]));
        let two = [at(0, 0), at(1920, 200)];
        assert_eq!(names(&two, 0), own(&[(0, "此屏幕"), (1, "右侧屏幕")]));
        assert_eq!(names(&two, 1), own(&[(1, "此屏幕"), (0, "左侧屏幕")]));
        let many = [
            at(-3840, 0),
            at(-1920, 0),
            at(0, 0),
            at(0, -1080),
            at(0, 1080),
            at(0, 0),
        ];
        assert_eq!(
            names(&many, 2),
            own(&[
                (2, "此屏幕"),
                (5, "镜像屏幕"),
                (3, "上方屏幕"),
                (4, "下方屏幕"),
                (1, "左侧屏幕 1"),
                (0, "左侧屏幕 2"),
            ])
        );
        assert!(named(&[], None, &at(0, 0)).is_empty());
        // The one in front of the person does not answer.
        let there = said(named(&two, None, &at(-1920, 0)));
        assert_eq!(there, own(&[(0, "右侧屏幕 1"), (1, "右侧屏幕 2")]));
        let there = said(named(&two[1..], None, &two[0]));
        assert_eq!(there, own(&[(0, "右侧屏幕")]));
        let english = lang::with(lang::Lang::En, || names(&many, 2));
        assert_eq!(
            english[..2],
            own(&[(2, "This Display"), (5, "Mirrored Display")])
        );
        assert_eq!(english[5].1, "Left Display 2");
    }
}
