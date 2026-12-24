//! Numbers a sum is worked out in: fractions, so that `0.1+0.2-0.3` is 0 and nothing typed is lost on the way.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Exact {
    over: i128,
    /// Always more than 0, and with no divisor in common with `over`.
    under: i128,
}

/// None of these has an answer when there is none, or when it needs more digits than there are: none is ever left out.
impl Exact {
    fn new(over: i128, under: i128) -> Option<Exact> {
        let by = divisor(over, under).checked_mul(under.signum())?;
        Some(Exact {
            over: over.checked_div(by)?,
            under: under.checked_div(by)?,
        })
    }

    /// Digits, with a point or without.
    pub fn read(written: &str) -> Option<Exact> {
        let (whole, part) = written.split_once('.').unwrap_or((written, ""));
        if part.contains('.') || (whole.is_empty() && part.is_empty()) {
            return None;
        }
        let part = part.trim_end_matches('0');
        let over = format!("0{whole}{part}").parse().ok()?;
        Exact::new(over, 10i128.checked_pow(part.len() as u32)?)
    }

    pub fn plus(self, other: Exact) -> Option<Exact> {
        let by = divisor(self.under, other.under);
        let mine = self.over.checked_mul(other.under / by)?;
        let others = other.over.checked_mul(self.under / by)?;
        let under = self.under.checked_mul(other.under / by)?;
        Exact::new(mine.checked_add(others)?, under)
    }

    pub fn times(self, other: Exact) -> Option<Exact> {
        let first = Exact::new(self.over, other.under)?;
        let second = Exact::new(other.over, self.under)?;
        let over = first.over.checked_mul(second.over)?;
        Exact::new(over, first.under.checked_mul(second.under)?)
    }

    pub fn over(self, other: Exact) -> Option<Exact> {
        self.times(Exact::new(other.under, other.over)?)
    }

    pub fn negative(self) -> Option<Exact> {
        self.times((-1).into())
    }

    pub fn value(self) -> f64 {
        self.over as f64 / self.under as f64
    }
}

impl From<i64> for Exact {
    fn from(whole: i64) -> Exact {
        Exact {
            over: whole.into(),
            under: 1,
        }
    }
}

/// The greatest both can be divided by, 0 only for 0 and 0.
fn divisor(a: i128, b: i128) -> i128 {
    let (mut a, mut b) = (a.unsigned_abs(), b.unsigned_abs());
    while b != 0 {
        (a, b) = (b, a % b);
    }
    i128::try_from(a).unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(written: &str) -> Exact {
        Exact::read(written).unwrap()
    }

    #[test]
    fn nothing_is_lost() {
        let third = Exact::from(1).over(3.into()).unwrap();
        assert_eq!(third.times(3.into()), Some(1.into()));
        let sum = read("0.1").plus(read("0.2")).unwrap();
        assert_eq!(sum, read(".30"));
        let less = read("0.3").negative().unwrap();
        assert_eq!(sum.plus(less), Some(0.into()));
        assert_eq!(less.over(less), Some(1.into()));
        assert_eq!(read("1299.50").value(), 1299.5);
        assert_eq!(read("5."), 5.into());
    }

    #[test]
    fn what_has_no_answer_has_none() {
        assert_eq!(Exact::from(1).over(0.into()), None);
        assert_eq!(Exact::from(0).over(0.into()), None);
        let long = format!("0.{}", "3".repeat(60));
        for text in ["", ".", "1.2.3", &"9".repeat(60), &long] {
            assert_eq!(Exact::read(text), None, "{text:?}");
        }
        let least = Exact::new(i128::MIN, 1).unwrap();
        assert_eq!(Exact::from(1).over(least), None);
        assert_eq!(least.negative(), None);
        assert_eq!(Exact::new(i128::MIN, i128::MIN), None);
        assert_eq!(read(&format!("2.5{}", "0".repeat(60))).value(), 2.5);
        let huge = read(&"9".repeat(38));
        assert_eq!(huge.times(huge), None);
        assert_eq!(huge.plus(huge), None);
    }
}
