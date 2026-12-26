//! What two lists have in common, in order (Myers).

/// More differences than this are not looked into: what lies between is taken as all changed.
const MOST: usize = 2000;

/// The pairs `(in a, in b)` of equal elements, increasing in both.
pub fn matches<T: PartialEq>(a: &[T], b: &[T]) -> Vec<(usize, usize)> {
    let head = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let (rest_a, rest_b) = (&a[head..], &b[head..]);
    let tail = rest_a
        .iter()
        .rev()
        .zip(rest_b.iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let mut out: Vec<_> = (0..head).map(|i| (i, i)).collect();
    let middle = between(
        &rest_a[..rest_a.len() - tail],
        &rest_b[..rest_b.len() - tail],
    );
    out.extend(middle.into_iter().map(|(x, y)| (x + head, y + head)));
    out.extend((0..tail).map(|i| (a.len() - tail + i, b.len() - tail + i)));
    out
}

/// The start of a way's last snake, and the diagonal it came from. A way that ran off an end is negative.
fn reach(ways: &[Vec<isize>], d: isize, k: isize, n: isize, m: isize) -> (isize, isize) {
    if d == 0 {
        return (0, 0);
    }
    let row = &ways[d as usize - 1];
    let at = |k: isize| {
        let i = usize::try_from(k + d - 1).ok();
        i.and_then(|i| row.get(i).copied()).unwrap_or(OFF)
    };
    let (left, up) = (at(k - 1) + 1, at(k + 1));
    let (x, from) = if left > up {
        (left, k - 1)
    } else {
        (up, k + 1)
    };
    if x > n || x - k > m || x < 0 {
        return (OFF, from);
    }
    (x, from)
}

const OFF: isize = isize::MIN / 2;

fn between<T: PartialEq>(a: &[T], b: &[T]) -> Vec<(usize, usize)> {
    // Each edit can close the length gap by at most one.
    if a.is_empty() || b.is_empty() || a.len().abs_diff(b.len()) > MOST {
        return Vec::new();
    }
    // With one element left, a match costs exactly the gap. Myers takes the first one.
    if let [x] = a {
        let pair = b.iter().position(|y| x == y).map(|j| (0, j));
        return pair.into_iter().collect();
    }
    if let [y] = b {
        let pair = a.iter().position(|x| x == y).map(|i| (i, 0));
        return pair.into_iter().collect();
    }
    let (n, m) = (a.len() as isize, b.len() as isize);
    let most = (a.len() + b.len()).min(MOST) as isize;
    // How far along `a` the best way with d differences comes on each diagonal, -d to d.
    let mut ways: Vec<Vec<isize>> = Vec::new();
    for d in 0..=most {
        let mut row = vec![OFF; 2 * d as usize + 1];
        for k in (-d..=d).step_by(2) {
            let (mut x, _) = reach(&ways, d, k, n, m);
            while x >= 0 && x < n && x - k < m && a[x as usize] == b[(x - k) as usize] {
                x += 1;
            }
            row[(k + d) as usize] = x;
            if x == n && x - k == m {
                return back(&ways, d, k, n, m);
            }
        }
        ways.push(row);
    }
    Vec::new()
}

fn back(ways: &[Vec<isize>], d: isize, mut k: isize, n: isize, m: isize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut x = n;
    for d in (0..=d).rev() {
        let (start, from) = reach(ways, d, k, n, m);
        while x > start {
            x -= 1;
            out.push((x as usize, (x - k) as usize));
        }
        if d > 0 {
            x = ways[d as usize - 1][(from + d - 1) as usize];
            k = from;
        }
    }
    out.reverse();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_single_element_keeps_the_first_match_between_common_ends() {
        let short = b"axb";
        let long = b"acxxdb";
        assert_eq!(matches(short, long), [(0, 0), (1, 2), (2, 5)]);
        assert_eq!(matches(long, short), [(0, 0), (2, 1), (5, 2)]);
        assert_eq!(matches(short, b"acdb"), [(0, 0), (2, 3)]);
        assert_eq!(matches(b"acdb", short), [(0, 0), (3, 2)]);
    }

    #[test]
    fn a_single_match_is_kept_up_to_the_edit_limit() {
        let mut long = vec![0; MOST + 1];
        long[1] = 1;
        assert_eq!(matches(&long, &[1]), [(1, 0)]);
        assert_eq!(matches(&[1], &long), [(0, 1)]);
        long.push(0);
        assert!(matches(&long, &[1]).is_empty());
        assert!(matches(&[1], &long).is_empty());
    }
}
