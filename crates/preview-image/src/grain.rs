//! Which dots of a row make a dot of another one that is longer or shorter: for both directions, the same way.

/// All that one dot of a shorter row is made of: what it covers, that at the edges as far as it does.
pub struct Cover {
    pub first: u32,
    pub last: u32,
    begin: f64,
    end: f64,
}

impl Cover {
    /// Of dot `n` of a row that is `to` long, of one that is `from` long.
    pub fn new(from: u32, to: u32, n: f64) -> Cover {
        let step = f64::from(from) / f64::from(to);
        let (begin, end) = (n * step, (n + 1.0) * step);
        let most = from.saturating_sub(1);
        let first = (begin as u32).min(most);
        let last = ((end - 1e-6).ceil() - 1.0) as u32;
        Cover {
            first,
            last: last.clamp(first, most),
            begin,
            end,
        }
    }

    /// How much of it that dot is.
    pub fn share(&self, m: u32) -> f32 {
        let covered = self.end.min(f64::from(m) + 1.0) - self.begin.max(f64::from(m));
        (covered / (self.end - self.begin)) as f32
    }
}

/// For each dot of the new row, the ones it is made of and how much each counts. What counts adds up to 1.
pub struct Axis {
    /// The first of them, and where its share is in `shares`.
    spans: Vec<(u32, u32)>,
    shares: Vec<f32>,
}

impl Axis {
    /// For the dots `part` of a row that is `to` long, of one that is `from` long. `rough` takes only the nearest.
    pub fn new(from: u32, to: u32, part: std::ops::Range<u32>, flip: bool, rough: bool) -> Axis {
        let step = f64::from(from) / f64::from(to);
        let last = from.saturating_sub(1);
        let mut axis = Axis {
            spans: Vec::with_capacity(part.len() + 1),
            shares: Vec::new(),
        };
        for n in part {
            let n = f64::from(if flip { to - 1 - n } else { n });
            let at = axis.shares.len() as u32;
            let first = if rough || from == to || step <= 0.5 {
                // Twice as large and more, each dot is seen as one.
                axis.shares.push(1.0);
                (((n + 0.5) * step) as u32).min(last)
            } else if step < 1.0 {
                // Between the two it is in the middle of.
                let middle = (n + 0.5) * step - 0.5;
                let first = middle.floor();
                let second = (middle - first) as f32;
                if first < 0.0 || first >= f64::from(last) {
                    axis.shares.push(1.0);
                    (first.max(0.0) as u32).min(last)
                } else {
                    axis.shares.extend([1.0 - second, second]);
                    first as u32
                }
            } else {
                let cover = Cover::new(from, to, n);
                let all = cover.first..=cover.last;
                axis.shares.extend(all.map(|m| cover.share(m)));
                cover.first
            };
            axis.spans.push((first, at));
        }
        axis.spans.push((0, axis.shares.len() as u32));
        axis
    }

    pub fn len(&self) -> usize {
        self.spans.len() - 1
    }

    /// The first dot this one is made of, and the shares from there on.
    pub fn at(&self, n: usize) -> (u32, &[f32]) {
        let ((first, from), (_, to)) = (self.spans[n], self.spans[n + 1]);
        (first, &self.shares[from as usize..to as usize])
    }

    /// Whether each is just another one.
    pub fn is_plain(&self) -> bool {
        self.shares.len() == self.len()
    }

    /// From the first to behind the last that any is made of.
    pub fn reach(&self) -> std::ops::Range<u32> {
        let ends = (0..self.len()).map(|n| {
            let (first, shares) = self.at(n);
            (first, first + shares.len() as u32)
        });
        let first = ends.clone().map(|e| e.0).min().unwrap_or(0);
        first..ends.map(|e| e.1).max().unwrap_or(0)
    }

    /// The same of a row that begins at `by` of that one.
    pub fn from(mut self, by: u32) -> Axis {
        let count = self.len();
        self.spans[..count].iter_mut().for_each(|s| s.0 -= by);
        self
    }

    /// Adds the row, as this makes it, to `to`: `share` of it. The colours count as much as is seen of them.
    pub fn add(&self, row: &[u8], clear: bool, share: f32, to: &mut [[f32; 4]]) {
        for (n, to) in to.iter_mut().enumerate() {
            let (first, shares) = self.at(n);
            let mut sum = [0.0_f32; 4];
            if clear {
                let dots = &row.as_chunks::<4>().0[first as usize..];
                for (dot, by) in dots.iter().zip(shares) {
                    let seen = f32::from(dot[3]) * by;
                    let part = seen / 255.0;
                    sum[0] += f32::from(dot[0]) * part;
                    sum[1] += f32::from(dot[1]) * part;
                    sum[2] += f32::from(dot[2]) * part;
                    sum[3] += seen;
                }
            } else {
                let dots = &row.as_chunks::<3>().0[first as usize..];
                for (dot, by) in dots.iter().zip(shares) {
                    sum[0] += f32::from(dot[0]) * by;
                    sum[1] += f32::from(dot[1]) * by;
                    sum[2] += f32::from(dot[2]) * by;
                    sum[3] += 255.0 * by;
                }
            }
            for (to, part) in to.iter_mut().zip(sum) {
                *to += part * share;
            }
        }
    }
}

/// The colours of a sum by themselves again.
pub fn dot(sum: [f32; 4]) -> [u8; 4] {
    let seen = sum[3];
    if seen < 0.5 {
        return [0; 4];
    }
    let part = |c: f32| (c * 255.0 / seen + 0.5) as u8;
    [part(sum[0]), part(sum[1]), part(sum[2]), (seen + 0.5) as u8]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shares_are_a_whole_and_nothing_is_left_out() {
        for (from, to) in [
            (1, 1),
            (7, 7),
            (7, 3),
            (9_000, 1),
            (100, 99),
            (3, 5),
            (1, 16),
            (5, 80),
        ] {
            for flip in [false, true] {
                let axis = Axis::new(from, to, 0..to, flip, false);
                let mut counts = vec![0.0; from as usize];
                for n in 0..axis.len() {
                    let (first, shares) = axis.at(n);
                    let all: f32 = shares.iter().sum();
                    assert!((all - 1.0).abs() < 1e-3, "{from} to {to}: {all}");
                    for (m, share) in shares.iter().enumerate() {
                        counts[first as usize + m] += share;
                    }
                }
                assert!(
                    counts.iter().all(|c| *c > 0.0),
                    "{from} to {to}: {counts:?}"
                );
                assert_eq!(axis.reach(), 0..from);
                if from >= to {
                    let share = to as f32 / from as f32;
                    assert!(counts.iter().all(|c| (c - share).abs() < 1e-3));
                }
            }
        }
    }

    #[test]
    fn a_part_is_as_in_the_whole() {
        for flip in [false, true] {
            let whole = Axis::new(1_000, 333, 0..333, flip, false);
            let part = Axis::new(1_000, 333, 100..200, flip, false);
            for n in 0..100 {
                assert_eq!(whole.at(n + 100), part.at(n));
            }
        }
    }

    #[test]
    fn as_large_as_it_is_each_dot_is_itself() {
        let axis = Axis::new(50_000, 50_000, 0..50_000, false, false);
        assert!(axis.is_plain());
        assert!((0..50_000).all(|n| axis.at(n).0 == n as u32));
        // And 16 times as large, sixteen are.
        let axis = Axis::new(3_000, 48_000, 0..48_000, false, false);
        assert!(axis.is_plain());
        assert!((0..48_000).all(|n| axis.at(n).0 == n as u32 / 16));
    }
}
