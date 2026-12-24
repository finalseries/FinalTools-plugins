//! A line of rates as a picture. The host draws no charts, but it shows pictures. What a person is to read is in the panel's
//! own texts, so there are no letters in it, and its colours are ones to be seen on a light and on a dark ground.

/// The place of a picture on the panel is 616 by 160, and the host keeps at most 1024 pixels of a side.
pub const SIZE: (usize, usize) = (1024, 266);

const LINE: [u8; 3] = [0x2f, 0x80, 0xed];
const GREY: [u8; 3] = [0x80, 0x88, 0x94];
/// Half as wide as the line, in pixels.
const HALF: f64 = 2.2;
const DOT: f64 = 7.0;
/// Room for the dot and the line's own width.
const EDGE: f64 = 12.0;

/// A PNG with a clear ground. The first and the last rate are at its ends, the lowest and the highest at its bottom and top,
/// and a broken line is at `mean`. None of fewer than two rates.
pub fn draw(rates: &[f64], mean: f64) -> Option<Vec<u8>> {
    let (wide, high) = SIZE;
    if rates.len() < 2 {
        return None;
    }
    let low = rates.iter().copied().fold(f64::INFINITY, f64::min);
    let top = rates.iter().copied().fold(0.0, f64::max);
    let (right, bottom) = (wide as f64 - EDGE, high as f64 - EDGE);
    // One that never changed goes through the middle.
    let up = |rate: f64| match top > low {
        true => bottom - (rate - low) / (top - low) * (bottom - EDGE),
        false => (bottom + EDGE) / 2.0,
    };
    let place = |(i, rate): (usize, &f64)| {
        let along = i as f64 / (rates.len() - 1) as f64;
        (EDGE + along * (right - EDGE), up(*rate))
    };
    let points: Vec<(f64, f64)> = rates.iter().enumerate().map(place).collect();

    let mut picture = Picture(vec![0; wide * high * 4]);
    for pair in points.windows(2) {
        let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
        for x in x0.ceil() as usize..=x1.floor() as usize {
            let line = y0 + (y1 - y0) * (x as f64 - x0) / (x1 - x0);
            // Two pieces meet in a column that is to be filled once.
            if x as f64 == x1 && x1 < right {
                continue;
            }
            for y in line.ceil() as usize..=bottom as usize {
                let down = (y as f64 - EDGE) / (bottom - EDGE);
                picture.lay(x, y, LINE, 0.24 * (1.0 - down) + 0.02);
            }
        }
    }
    let middle = up(mean) as usize;
    for x in (EDGE as usize..right as usize).filter(|x| x % 14 < 7) {
        picture.lay(x, middle, GREY, 0.8);
        picture.lay(x, middle + 1, GREY, 0.8);
    }
    picture.stroke(&points, HALF);
    let end = points[points.len() - 1];
    picture.stroke(&[end, end], DOT);

    let mut out = Vec::new();
    let mut png = png::Encoder::new(&mut out, wide as u32, high as u32);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    let mut writer = png.write_header().ok()?;
    writer.write_image_data(&picture.0).ok()?;
    writer.finish().ok()?;
    Some(out)
}

struct Picture(Vec<u8>);

impl Picture {
    /// A colour over what is there.
    fn lay(&mut self, x: usize, y: usize, colour: [u8; 3], part: f64) {
        let at = (y * SIZE.0 + x) * 4;
        let Some(there) = self.0.get_mut(at..at + 4).filter(|_| x < SIZE.0) else {
            return;
        };
        let under = f64::from(there[3]) / 255.0 * (1.0 - part);
        let all = part + under;
        if all > 0.0 {
            for (old, new) in there.iter_mut().zip(colour) {
                *old = ((f64::from(new) * part + f64::from(*old) * under) / all).round() as u8;
            }
            there[3] = (all * 255.0).round() as u8;
        }
    }

    /// All pieces as one shape: where two of them meet it is not darker.
    fn stroke(&mut self, points: &[(f64, f64)], half: f64) {
        let (wide, high) = SIZE;
        let mut cover = vec![0.0f64; wide * high];
        for pair in points.windows(2) {
            let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
            let (dx, dy) = (x1 - x0, y1 - y0);
            let length = dx * dx + dy * dy;
            let from = |a: f64, b: f64| (a.min(b) - half - 1.0).max(0.0) as usize;
            let to = |a: f64, b: f64, most: usize| ((a.max(b) + half + 1.0) as usize).min(most - 1);
            for y in from(y0, y1)..=to(y0, y1, high) {
                for x in from(x0, x1)..=to(x0, x1, wide) {
                    let (px, py) = (x as f64 - x0, y as f64 - y0);
                    let along = if length > 0.0 {
                        ((px * dx + py * dy) / length).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let away = (px - along * dx).hypot(py - along * dy);
                    let here = &mut cover[y * wide + x];
                    *here = here.max((half + 0.5 - away).clamp(0.0, 1.0));
                }
            }
        }
        for (at, part) in cover.into_iter().enumerate().filter(|(_, p)| *p > 0.0) {
            self.lay(at % wide, at / wide, LINE, part);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixels(rates: &[f64]) -> Vec<u8> {
        let bytes = draw(rates, rates[0]).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
            .read_info()
            .unwrap();
        let mut out = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut out).unwrap();
        out
    }

    #[test]
    fn the_line_goes_from_the_first_rate_to_the_last() {
        let (wide, high) = SIZE;
        let rising = pixels(&[1.0, 2.0]);
        let clear = |x: usize, y: usize| rising[(y * wide + x) * 4 + 3];
        let edge = EDGE as usize;
        assert_eq!(clear(edge, high - 1 - edge), 255, "low on the left");
        assert_eq!(clear(wide - 1 - edge, edge), 255, "high on the right");
        assert_eq!(clear(edge, high / 2), 0, "nothing over the line");
        assert!(clear(wide - 1 - edge, high / 2) > 0, "filled under it");
        let still = pixels(&[3.0, 3.0, 3.0]);
        assert_eq!(still[(high / 2 * wide + wide / 2) * 4 + 3], 255);
        assert!(draw(&[1.0], 1.0).is_none() && draw(&[], 1.0).is_none());
    }
}
