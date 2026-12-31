//! A picture of a game, as small as the game paints it.

use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use std::io::{Read, Write};

/// No console paints more.
const MOST: u32 = 256;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    /// Red, green and blue from the lowest byte up, as mGBA has them. The highest byte is 0.
    pub points: Vec<u32>,
}

impl Picture {
    pub fn of(game: &mgba_core::Game) -> Picture {
        let (width, height) = game.size();
        let mut points = Vec::with_capacity(width * height);
        for row in game.rows() {
            points.extend(row.iter().map(|p| p & 0xff_ffff));
        }
        Picture {
            width,
            height,
            points,
        }
    }

    pub fn new(width: usize, height: usize, at: impl Fn(usize, usize) -> u32) -> Picture {
        let all = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
        Picture {
            width,
            height,
            points: all.map(|(x, y)| at(x, y)).collect(),
        }
    }

    /// How wide it is for its height.
    pub fn ratio(&self) -> f32 {
        self.width as f32 / self.height as f32
    }

    /// Each point as a square of `times`, in the order of bytes that the window wants: blue first, and nothing shines through.
    pub fn enlarged(&self, times: usize) -> Vec<u8> {
        let wide = self.width * times * 4;
        let mut all = vec![0; wide * self.height * times];
        for (row, block) in self
            .points
            .chunks_exact(self.width)
            .zip(all.chunks_exact_mut(wide * times))
        {
            let (first, rest) = block.split_at_mut(wide);
            for (point, to) in row.iter().zip(first.chunks_exact_mut(times * 4)) {
                let [r, g, b, _] = point.to_le_bytes();
                for one in to.as_chunks_mut::<4>().0 {
                    *one = [b, g, r, 255];
                }
            }
            for line in rest.chunks_exact_mut(wide) {
                line.copy_from_slice(first);
            }
        }
        all
    }

    pub fn to_png(&self) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        let mut png = png::Encoder::new(&mut out, self.width as u32, self.height as u32);
        png.set_color(png::ColorType::Rgb);
        let rgb = self.points.iter().flat_map(|p| {
            let [r, g, b, _] = p.to_le_bytes();
            [r, g, b]
        });
        let rgb: Vec<u8> = rgb.collect();
        png.write_header().ok()?.write_image_data(&rgb).ok()?;
        Some(out)
    }

    /// One that [`Picture::to_png`] wrote.
    pub fn from_png(file: &[u8]) -> Option<Picture> {
        let mut png = png::Decoder::new(std::io::Cursor::new(file))
            .read_info()
            .ok()?;
        let about = png.info();
        let (width, height) = about.size();
        let fits = (1..=MOST).contains(&width) && (1..=MOST).contains(&height);
        let kind = (about.color_type, about.bit_depth);
        if !fits || kind != (png::ColorType::Rgb, png::BitDepth::Eight) {
            return None;
        }
        let mut rgb = vec![0; png.output_buffer_size()?];
        png.next_frame(&mut rgb).ok()?;
        let point = |[r, g, b]: &[u8; 3]| u32::from_le_bytes([*r, *g, *b, 0]);
        Some(Picture {
            width: width as usize,
            height: height as usize,
            points: rgb.as_chunks::<3>().0.iter().map(point).collect(),
        })
    }

    /// How much there is to see in it: how many colours, and next to nothing when most of it is one.
    pub fn liveliness(&self) -> usize {
        let mut colours: Vec<u32> = self.points.iter().map(|p| p & 0xf8_f8f8).collect();
        colours.sort_unstable();
        let (mut count, mut largest) = (0, 0);
        for same in colours.chunk_by(|a, b| a == b) {
            count += 1;
            largest = largest.max(same.len());
        }
        let rest = self.points.len() - largest;
        // Beyond some there is no telling which is the better one.
        count.min(48) * (rest * 100 / self.points.len().max(1)).min(60)
    }
}

/// A moment of a game as a file: it is mostly zeros, and what is broken is noticed.
const MARK: &[u8] = b"FTRETRO1";
/// No moment is as large.
const LARGEST: u64 = 8 << 20;

pub fn pack(moment: &[u8]) -> Vec<u8> {
    let mut to = ZlibEncoder::new(MARK.to_vec(), Compression::fast());
    // Into memory: that does not fail.
    let _ = to.write_all(moment);
    to.finish().unwrap_or_default()
}

pub fn unpack(file: &[u8]) -> Option<Vec<u8>> {
    let packed = file.strip_prefix(MARK)?;
    let mut all = Vec::new();
    ZlibDecoder::new(packed)
        .take(LARGEST)
        .read_to_end(&mut all)
        .ok()?;
    (!all.is_empty() && (all.len() as u64) < LARGEST).then_some(all)
}

/// What there is to see while there is no game: a town of hills at dusk, painted here.
pub fn dusk() -> Picture {
    const EVEN: [f32; 16] = [
        0., 8., 2., 10., 12., 4., 14., 6., 3., 11., 1., 9., 15., 7., 13., 5.,
    ];
    const SKY: [u32; 7] = [
        0x3a1416, 0x5c222c, 0x7c3456, 0x864a96, 0x7c6ad6, 0x76a0f6, 0x92cefc,
    ];
    // How low, how high, how wide, and in which colour.
    const HILLS: [(f32, f32, f32, u32); 3] = [
        (92., 5., 23., 0x864a8a),
        (101., 6., 31., 0x7a3555),
        (114., 5., 19., 0x58232e),
    ];
    const BIRD: [(usize, usize, usize, usize); 5] = [
        (119, 38, 3, 12),
        (116, 46, 9, 2),
        (117, 48, 7, 2),
        (118, 50, 5, 1),
        (119, 51, 3, 1),
    ];
    let mut picture = Picture::new(240, 160, |x, y| {
        let at = (y as f32 / 104. * 6.).min(5.99);
        let step = at as usize;
        let more = at - step as f32 > EVEN[y % 4 * 4 + x % 4] / 16.;
        SKY[(step + usize::from(more)).min(6)]
    });
    let mut seed = 7_u64;
    let mut any = |of: f32| {
        seed = seed * 16807 % 2_147_483_647;
        seed as f32 / 2_147_483_647. * of
    };
    for _ in 0..46 {
        let (light, x, y) = (0.35 + any(0.6), any(240.) as usize, any(62.) as usize);
        let point = &mut picture.points[y * 240 + x];
        let shine = |c: u8| (f32::from(c) + (255. - f32::from(c)) * light) as u8;
        let [r, g, b, _] = point.to_le_bytes();
        *point = u32::from_le_bytes([shine(r), shine(g), shine(b), 0]);
    }
    for y in 0..160 {
        for x in 0..240 {
            let (dx, dy) = (x as f32 - 119.5, y as f32 - 82.);
            let point = &mut picture.points[y * 240 + x];
            if dx * dx + dy * dy < 182. {
                *point = 0xd6f3ff;
            }
            for (low, high, wide, colour) in HILLS {
                let along = x as f32 / wide;
                let top = low + along.sin() * high + (along * 2.7 + 1.).sin() * high * 0.45;
                if y as f32 >= top.round() {
                    *point = colour;
                }
            }
            if (BIRD.iter())
                .any(|(l, t, w, h)| (*l..l + w).contains(&x) && (*t..t + h).contains(&y))
            {
                *point = 0xffffff;
            }
        }
    }
    picture
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_the_same_after_a_file() {
        let picture = dusk();
        let file = picture.to_png().unwrap();
        assert_eq!(Picture::from_png(&file), Some(picture));
        assert_eq!(Picture::from_png(&file[..file.len() / 2]), None);
        assert_eq!(Picture::from_png(b"no picture"), None);
    }

    #[test]
    fn a_point_is_a_square() {
        let picture = Picture::new(2, 1, |x, _| if x == 0 { 0x0000ff } else { 0x112233 });
        let large = picture.enlarged(2);
        let (red, other) = ([0, 0, 255, 255], [0x11, 0x22, 0x33, 255]);
        let row = [red, red, other, other].concat();
        assert_eq!(large, [row.clone(), row].concat());
    }

    #[test]
    fn a_broken_moment_is_noticed() {
        let moment: Vec<u8> = (0..60_000_u32).map(|n| (n / 700) as u8).collect();
        let file = pack(&moment);
        assert!(file.len() < moment.len() / 10);
        assert_eq!(unpack(&file).unwrap(), moment);
        let mut broken = file.clone();
        *broken.last_mut().unwrap() ^= 1;
        assert_eq!(unpack(&broken), None);
        assert_eq!(unpack(&file[..file.len() - 9]), None);
        assert_eq!(unpack(b"FTRETRO1"), None);
        assert_eq!(unpack(b""), None);
    }

    #[test]
    fn a_lively_picture_is_told_from_an_empty_one() {
        let empty = Picture::new(240, 160, |_, _| 0xffffff);
        let line = Picture::new(240, 160, |_, y| if y == 80 { 0 } else { 0xffffff });
        assert_eq!(empty.liveliness(), 0);
        assert!(line.liveliness() < dusk().liveliness() / 10);
    }
}
