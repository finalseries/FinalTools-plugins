//! Takes the background of a picture away where that is of one colour. Nothing is guessed about what is in the picture: what has
//! the colour of its borders goes, from there inwards.

use crate::{Failed, Result};

/// As much of the border has to be of the one colour, in hundredths.
const SHARE: usize = 60;
/// A dot is of the colour if it is as near to it as this at least, in a picture that lost something too, and at most.
const NEAR: [u32; 3] = [12, 26, 40];
/// So many dots beside the background may have some of it in them.
const EDGE: usize = 2;
/// So far from them it is looked for what they are made of.
const ROUND: usize = 3;

/// Beside what is drawn a JPEG leaves a few dots that are nearly of the colour: as many at most, and no further from it.
const SPECK: usize = 40;
const SPECK_FAR: u32 = 70;

/// How far apart two colours are: where they are furthest.
fn far(one: &[u8; 4], other: [u8; 3]) -> u32 {
    let each = one.iter().zip(other);
    each.map(|(a, b)| u32::from(a.abs_diff(b)))
        .max()
        .unwrap_or(0)
}

/// `inside`: what is of that colour in the middle of the picture goes too, with nothing between it and the border or not.
/// `is_lossy`: beside what is drawn the colour may be a little off.
pub fn background(rgba: &mut [u8], width: usize, is_lossy: bool, inside: bool) -> Result<()> {
    let dots = rgba.as_chunks_mut::<4>().0;
    let (colour, differs) = colour(dots, width)?;
    let near = differs.clamp(NEAR[usize::from(is_lossy)], NEAR[2]);
    let mut goes = spread(dots, width, colour, near, inside);
    specks(dots, width, colour, &mut goes);
    if goes.iter().all(|g| *g) {
        return Err(Failed::NotPlain);
    }
    let edge = beside(&goes, width);
    let from = dots.to_vec();
    for (n, dot) in dots.iter_mut().enumerate() {
        if goes[n] {
            *dot = [0; 4];
        } else if edge[n] && far(dot, colour) > near {
            // What is of the colour and stays is meant to: it is inside.
            mix(dot, n, &from, &goes, width, (colour, near));
        }
    }
    Ok(())
}

/// That of the border, and how far from it a dot may be that is meant to be the same.
fn colour(dots: &[[u8; 4]], width: usize) -> Result<([u8; 3], u32)> {
    let height = dots.len() / width;
    let last = (height - 1) * width;
    let sides = (0..height).flat_map(|y| [y * width, y * width + width - 1]);
    let border: Vec<[u8; 4]> = (0..width)
        .chain(last..last + width)
        .chain(sides)
        .map(|n| dots[n])
        .collect();
    let seen: Vec<&[u8; 4]> = border.iter().filter(|d| d[3] > 127).collect();
    if seen.len() * 100 < border.len() * SHARE {
        return Err(Failed::NoBackground);
    }
    // The most common one, whatever little it differs from one dot to the next.
    let mut counts = std::collections::HashMap::<[u8; 3], usize>::new();
    for dot in &seen {
        *counts
            .entry([dot[0] >> 4, dot[1] >> 4, dot[2] >> 4])
            .or_default() += 1;
    }
    let most = counts
        .into_iter()
        .max_by_key(|(colour, count)| (*count, *colour));
    let about = most.map_or([0; 3], |(c, _)| c.map(|n| n << 4 | 8));
    let alike: Vec<&&[u8; 4]> = seen.iter().filter(|d| far(d, about) <= 24).collect();
    if alike.len() * 100 < border.len() * SHARE {
        return Err(Failed::NotPlain);
    }
    let middle = |n: usize| {
        let mut all: Vec<u8> = alike.iter().map(|d| d[n]).collect();
        let half = all.len() / 2;
        *all.select_nth_unstable(half).1
    };
    let colour = [middle(0), middle(1), middle(2)];
    // As much as nearly all of it differs, and as much again.
    let mut fars: Vec<u32> = alike.iter().map(|d| far(d, colour)).collect();
    let most = fars.len() * 98 / 100;
    let differs = *fars.select_nth_unstable(most.min(alike.len() - 1)).1;
    Ok((colour, differs * 2 + 4))
}

/// Which dots go.
fn spread(dots: &[[u8; 4]], width: usize, colour: [u8; 3], near: u32, inside: bool) -> Vec<bool> {
    let is_it = |n: usize| dots[n][3] == 0 || far(&dots[n], colour) <= near;
    if inside {
        return (0..dots.len()).map(is_it).collect();
    }
    let mut goes = vec![false; dots.len()];
    let height = dots.len() / width;
    let mut next: Vec<usize> = (0..width)
        .chain(dots.len() - width..dots.len())
        .chain((0..height).flat_map(|y| [y * width, y * width + width - 1]))
        .collect();
    while let Some(n) = next.pop() {
        if goes[n] || !is_it(n) {
            continue;
        }
        goes[n] = true;
        let x = n % width;
        next.extend((x > 0).then(|| n - 1));
        next.extend((x + 1 < width).then(|| n + 1));
        next.extend(n.checked_sub(width));
        next.extend(Some(n + width).filter(|n| *n < dots.len()));
    }
    goes
}

/// What is left of the background by itself goes too.
fn specks(dots: &[[u8; 4]], width: usize, colour: [u8; 3], goes: &mut [bool]) {
    let mut seen = goes.to_vec();
    let mut next = Vec::new();
    for first in 0..dots.len() {
        if seen[first] {
            continue;
        }
        // All that hangs together, over the corners too.
        seen[first] = true;
        next.push(first);
        let mut all = Vec::new();
        let (mut count, mut most) = (0, 0);
        while let Some(n) = next.pop() {
            count += 1;
            most = most.max(far(&dots[n], colour));
            if all.len() <= SPECK {
                all.push(n);
            }
            let (x, y) = (n % width, n / width);
            for y in y.saturating_sub(1)..(y + 2).min(dots.len() / width) {
                for x in x.saturating_sub(1)..(x + 2).min(width) {
                    let n = y * width + x;
                    if !std::mem::replace(&mut seen[n], true) {
                        next.push(n);
                    }
                }
            }
        }
        if count <= SPECK && most <= SPECK_FAR {
            all.into_iter().for_each(|n| goes[n] = true);
        }
    }
}

/// Whether a dot has one that goes near it.
fn beside(goes: &[bool], width: usize) -> Vec<bool> {
    // Along the rows, and then along what came of it from row to row.
    let along: Vec<bool> = goes
        .chunks_exact(width)
        .flat_map(|row| {
            (0..width)
                .map(|x| row[x.saturating_sub(EDGE)..(x + EDGE + 1).min(width)].contains(&true))
        })
        .collect();
    let height = goes.len() / width;
    let any = |n: usize| {
        let (x, y) = (n % width, n / width);
        let mut rows = y.saturating_sub(EDGE)..(y + EDGE + 1).min(height);
        rows.any(|y| along[y * width + x])
    };
    (0..goes.len()).map(any).collect()
}

/// A dot at the edge is a mix of the background and of what is beside it. It becomes that alone, as much of it as there was.
fn mix(
    dot: &mut [u8; 4],
    n: usize,
    from: &[[u8; 4]],
    goes: &[bool],
    width: usize,
    (colour, near): ([u8; 3], u32),
) {
    let (x, y, height) = (n % width, n / width, from.len() / width);
    let own = far(dot, colour);
    // What is hardly another colour is not by itself what is there.
    let mut whole = own.max(near * 4);
    for y in y.saturating_sub(ROUND)..(y + ROUND + 1).min(height) {
        for x in x.saturating_sub(ROUND)..(x + ROUND + 1).min(width) {
            let n = y * width + x;
            if !goes[n] {
                whole = whole.max(far(&from[n], colour));
            }
        }
    }
    if own == whole {
        return;
    }
    let part = own as f32 / whole as f32;
    for (c, behind) in dot.iter_mut().zip(colour) {
        let behind = f32::from(behind);
        *c = (behind + (f32::from(*c) - behind) / part)
            .round()
            .clamp(0.0, 255.0) as u8;
    }
    let seen = own.saturating_sub(near) as f32 / (whole - near) as f32;
    dot[3] = (f32::from(dot[3]) * seen).round() as u8;
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIDE: usize = 60;
    const BLUE: [f32; 3] = [200.0, 220.0, 250.0];
    const RED: [f32; 3] = [220.0, 30.0, 40.0];

    /// A ring of red on blue that is a little uneven, its edges as soft as they are drawn.
    fn ring() -> Vec<u8> {
        let dot = |n: usize| {
            let (x, y) = ((n % SIDE) as f32 - 29.5, (n / SIDE) as f32 - 29.5);
            let out = x.hypot(y);
            let red = (20.5 - out).clamp(0.0, 1.0) * (out - 9.5).clamp(0.0, 1.0);
            let noise = (n * 7 % 5) as f32 - 2.0;
            let of = |c: usize| (BLUE[c] * (1.0 - red) + RED[c] * red + noise) as u8;
            [of(0), of(1), of(2), 255]
        };
        (0..SIDE * SIDE).flat_map(dot).collect()
    }

    fn at(rgba: &[u8], x: usize, y: usize) -> &[u8] {
        &rgba[(y * SIDE + x) * 4..][..4]
    }

    #[test]
    fn what_is_around_goes_and_what_is_inside_if_it_is_to() {
        for inside in [false, true] {
            let mut all = ring();
            background(&mut all, SIDE, false, inside).unwrap();
            assert_eq!(at(&all, 0, 0), [0; 4]);
            assert_eq!(at(&all, 30, 5)[3], 0);
            assert_eq!(at(&all, 30, 15)[3], 255);
            assert_eq!(at(&all, 30, 30)[3], if inside { 0 } else { 255 });
        }
    }

    #[test]
    fn nothing_of_the_background_is_left_at_the_edge() {
        let mut all = ring();
        background(&mut all, SIDE, false, true).unwrap();
        let mut soft = 0;
        for dot in all.as_chunks::<4>().0 {
            soft += usize::from((1..255).contains(&dot[3]));
            if dot[3] > 60 {
                assert!(far(dot, RED.map(|c| c as u8)) < 40, "{dot:?}");
            }
        }
        assert!(soft > 50, "{soft}");
    }

    #[test]
    fn what_is_inside_of_a_thin_line_stays() {
        let mut all = vec![255; SIDE * SIDE * 4];
        for (x, y) in (0..9).map(|n| (20 + n % 3, 20 + n / 3)) {
            if (x, y) != (21, 21) {
                all[(y * SIDE + x) * 4..][..3].fill(0);
            }
        }
        background(&mut all, SIDE, false, false).unwrap();
        assert_eq!(at(&all, 21, 21), [255; 4]);
        assert_eq!(at(&all, 20, 20), [0, 0, 0, 255]);
        assert_eq!(at(&all, 19, 20), [0; 4]);
    }

    #[test]
    fn a_speck_goes_and_a_small_thing_stays() {
        let mut all = ring();
        let mut put = |x: usize, y: usize, colour: [u8; 3]| {
            all[(y * SIDE + x) * 4..][..3].copy_from_slice(&colour);
        };
        put(3, 3, [170, 190, 220]);
        put(50, 3, [0, 0, 0]);
        background(&mut all, SIDE, false, false).unwrap();
        assert_eq!(at(&all, 3, 3)[3], 0);
        assert_eq!(at(&all, 50, 3), [0, 0, 0, 255]);
    }

    #[test]
    fn what_has_no_background_of_one_colour_says_so() {
        let mut many: Vec<u8> = (0..SIDE * SIDE)
            .flat_map(|n| [(n % SIDE * 4) as u8, (n / SIDE * 4) as u8, 90, 255])
            .collect();
        let made = background(&mut many, SIDE, false, false);
        assert!(matches!(made, Err(Failed::NotPlain)));
        let made = background(&mut [0; SIDE * SIDE * 4], SIDE, false, false);
        assert!(matches!(made, Err(Failed::NoBackground)));
        let made = background(&mut [255; SIDE * SIDE * 4], SIDE, false, false);
        assert!(matches!(made, Err(Failed::NotPlain)));
        // Of a single dot all is border.
        assert!(background(&mut [9, 9, 9, 255], 1, false, false).is_err());
    }
}
