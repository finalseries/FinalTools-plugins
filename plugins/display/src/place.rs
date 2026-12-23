//! Where the monitors are, from the one the person looks at: two of one kind have the same name, and some have none.

/// The one the person looks at.
pub const HERE: &str = "此屏幕";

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

/// The monitors in the order they are shown, by their index, each with its place in words: number `here` first,
/// then the nearest to it, which is at `from`. One alone has no words, since there is nothing to tell it from. With no
/// `here`, the one the person looks at is none of these, and none is called so.
pub fn named(areas: &[Area], here: Option<usize>, from: &Area) -> Vec<(usize, String)> {
    if here.is_some() && areas.len() == 1 {
        return vec![(0, String::new())];
    }
    let mut others: Vec<usize> = (0..areas.len()).filter(|i| Some(*i) != here).collect();
    others.sort_by_key(|i| {
        let (x, y) = areas[*i].away(from);
        (x.abs() + y.abs(), x, y)
    });
    let sides: Vec<&str> = others.iter().map(|i| side(areas[*i].away(from))).collect();
    let mut all = Vec::from_iter(here.map(|here| (here, HERE.to_string())));
    for (at, (i, side)) in others.iter().zip(&sides).enumerate() {
        let same = |sides: &[&str]| sides.iter().filter(|s| *s == side).count();
        let name = if same(&sides) > 1 {
            format!("{side} {}", same(&sides[..=at]))
        } else {
            side.to_string()
        };
        all.push((*i, name));
    }
    all
}

fn side((x, y): (i64, i64)) -> &'static str {
    match (x, y) {
        (0, 0) => "镜像屏幕",
        _ if x.abs() >= y.abs() && x < 0 => "左侧屏幕",
        _ if x.abs() >= y.abs() => "右侧屏幕",
        _ if y < 0 => "上方屏幕",
        _ => "下方屏幕",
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
        named(areas, Some(here), &areas[here])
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
        let there = named(&two, None, &at(-1920, 0));
        assert_eq!(there, own(&[(0, "右侧屏幕 1"), (1, "右侧屏幕 2")]));
        let there = named(&two[1..], None, &two[0]);
        assert_eq!(there, own(&[(0, "右侧屏幕")]));
    }
}
