//! How numbers are written where the person lives, as Windows is set.

use lang::trf;

/// What [`crate::system::region`] finds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    /// None for the person's own, with what they changed of it.
    pub(crate) name: Option<String>,
    pub(crate) decimal: String,
    pub(crate) thousands: String,
    /// How many digits stand together, from the last on. The last of these goes on for the rest, if it `repeats`.
    pub(crate) groups: Vec<usize>,
    pub(crate) repeats: bool,
}

impl Region {
    /// `grouping` is as Windows writes it: `3;0`, or `3;2;0` where only the last three stand together and then two each.
    pub(crate) fn new(
        name: Option<&str>,
        decimal: String,
        thousands: String,
        grouping: &str,
    ) -> Region {
        let mut groups: Vec<usize> = grouping.split(';').map_while(|n| n.parse().ok()).collect();
        let repeats = groups.len() > 1 && groups.last() == Some(&0);
        groups.retain(|n| *n > 0);
        Region {
            name: name.map(String::from),
            decimal,
            thousands,
            groups,
            repeats,
        }
    }

    pub fn number(&self, n: u64) -> String {
        let digits = n.to_string();
        let mut parts = Vec::new();
        let mut end = digits.len();
        let last = self.groups.last().copied().filter(|_| self.repeats);
        let mut groups = self.groups.iter().copied().chain(last.into_iter().cycle());
        while let Some(group) = groups.next().filter(|group| *group < end) {
            parts.push(&digits[end - group..end]);
            end -= group;
        }
        parts.push(&digits[..end]);
        parts.reverse();
        parts.join(&self.thousands)
    }

    /// In a unit that reads well, and exactly.
    pub fn size(&self, bytes: u64) -> String {
        const UNITS: [&str; 6] = ["KB", "MB", "GB", "TB", "PB", "EB"];
        let exactly = self.bytes(bytes);
        if bytes < 1_024 {
            return exactly;
        }
        trf!(
            "{}（{exactly}）",
            "{} ({exactly})",
            self.short(bytes, &UNITS)
        )
    }

    fn bytes(&self, bytes: u64) -> String {
        let number = self.number(bytes);
        match bytes {
            1 => trf!("{number} 字节", "{number} byte"),
            _ => trf!("{number} 字节", "{number} bytes"),
        }
    }

    /// In a unit that reads well alone.
    pub fn about(&self, bytes: u64) -> String {
        if bytes < 1_024 {
            return self.bytes(bytes);
        }
        self.short(bytes, &["KB", "MB", "GB", "TB", "PB", "EB"])
    }

    fn short(&self, bytes: u64, units: &[&str]) -> String {
        let (mut n, mut unit) = (0, 0);
        for (at, _) in units.iter().enumerate() {
            let one = 1_u128 << (10 * (at + 1));
            // In hundredths, the nearest.
            (n, unit) = ((u128::from(bytes) * 100 + one / 2) / one, at);
            if n < 1_024 * 100 {
                break;
            }
        }
        let whole = self.number((n / 100) as u64);
        let rest = format!("{:02}", n % 100);
        let rest = rest.trim_end_matches('0');
        let point = if rest.is_empty() { "" } else { &self.decimal };
        format!("{whole}{point}{rest} {}", units[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system;

    fn us() -> Region {
        Region::new(None, ".".into(), ",".into(), "3;0")
    }

    #[test]
    fn digits_stand_together_as_people_there_write_them() {
        let with =
            |thousands: &str, grouping| Region::new(None, ".".into(), thousands.into(), grouping);
        for (region, text) in [
            (us(), "1,234,567,890"),
            (with(",", "3;2;0"), "1,23,45,67,890"),
            (with("\u{A0}", "3;0"), "1\u{A0}234\u{A0}567\u{A0}890"),
            (with(".", "3"), "1234567.890"),
            (with(",", "4;0"), "12,3456,7890"),
            (with(",", "0"), "1234567890"),
            (with(",", ""), "1234567890"),
        ] {
            assert_eq!(region.number(1_234_567_890), text);
        }
        assert_eq!(us().number(0), "0");
        assert_eq!(us().number(999), "999");
        assert_eq!(us().number(1_000), "1,000");
    }

    #[test]
    fn sizes_are_rounded_to_two_digits_and_said_exactly() {
        for (bytes, text) in [
            (0, "0 字节"),
            (1_023, "1,023 字节"),
            (1_024, "1 KB（1,024 字节）"),
            (1_536, "1.5 KB（1,536 字节）"),
            (1_029, "1 KB（1,029 字节）"),
            (1_030, "1.01 KB（1,030 字节）"),
            (1_048_575, "1 MB（1,048,575 字节）"),
            (1_048_570, "1,023.99 KB（1,048,570 字节）"),
            (1_048_576, "1 MB（1,048,576 字节）"),
            (1 << 30, "1 GB（1,073,741,824 字节）"),
            (u64::MAX, "16 EB（18,446,744,073,709,551,615 字节）"),
        ] {
            assert_eq!(us().size(bytes), text);
        }
        let there = Region::new(None, ",".into(), ".".into(), "3;0");
        assert_eq!(there.size(1_536), "1,5 KB（1.536 字节）");
        assert_eq!(there.about(1_536), "1,5 KB");
    }

    #[test]
    fn windows_knows_how_it_is_written_elsewhere() {
        // 2024-02-03 16:05 UTC
        let time = 133_514_355_000_000_000;
        let of = |name| {
            let region = system::region(Some(name));
            let time = system::time(time, &region).unwrap();
            (region.size(1_536), time)
        };
        let (size, time_there) = of("de-DE");
        assert_eq!(size, "1,5 KB（1.536 字节）");
        assert!(time_there.contains(".02.2024"), "{time_there}");
        let (size, time_there) = of("en-US");
        assert_eq!(size, "1.5 KB（1,536 字节）");
        assert!(time_there.starts_with("2/"), "{time_there}");
        assert!(time_there.ends_with('M'), "{time_there}");
        assert_eq!(system::region(Some("hi-IN")).number(1_234_567), "12,34,567");
        assert!(system::time(time, &system::region(None)).is_some());
        // No time at all, one that was never set, and one there is no word for.
        for none in [0, 1, 9_000_000_000, u64::MAX] {
            assert_eq!(system::time(none, &us()), None, "{none}");
        }
    }
}
