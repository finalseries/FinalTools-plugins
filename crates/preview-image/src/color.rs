//! From the dots as a file has them to what is seen: sRGB, eight bits a colour, blue first. How a file describes its colours
//! is not to be relied on: what makes no sense is as if there were nothing.

use std::panic::catch_unwind;
use std::sync::Arc;

use moxcms::{
    CicpColorPrimaries, CicpProfile, ColorProfile, DataColorSpace, Layout, MatrixCoefficients,
    ToneReprCurve, TransferCharacteristics, Transform16BitExecutor, Transform8BitExecutor,
    TransformOptions,
};

/// How a decoder gives the dots of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dots {
    Bgr,
    Bgra,
    Rgb,
    Rgba,
    Gray,
    /// And how much is seen of it.
    GrayClear,
    Cmyk,
    /// These with 16 bits a colour.
    Rgb16,
    Rgba16,
    Gray16,
    GrayClear16,
}

impl Dots {
    pub fn bytes(self) -> usize {
        match self {
            Dots::Gray => 1,
            Dots::Gray16 | Dots::GrayClear => 2,
            Dots::Bgr | Dots::Rgb => 3,
            Dots::Bgra | Dots::Rgba | Dots::Cmyk | Dots::GrayClear16 => 4,
            Dots::Rgb16 => 6,
            Dots::Rgba16 => 8,
        }
    }

    pub fn is_clear(self) -> bool {
        matches!(
            self,
            Dots::Bgra | Dots::Rgba | Dots::Rgba16 | Dots::GrayClear | Dots::GrayClear16
        )
    }
}

/// What a file says of its colours.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Described {
    /// Then they are sRGB.
    #[default]
    Nothing,
    Icc(Vec<u8>),
    /// By the numbers that films use for the colours and for how bright they are:
    /// <https://www.itu.int/rec/T-REC-H.273>
    Coded {
        primaries: u8,
        transfer: u8,
    },
    /// By the exponent, and where white and the three colours are.
    Curve {
        exponent: f32,
        points: Option<[(f32, f32); 4]>,
    },
}

const PQ: u8 = 16;
const HLG: u8 = 18;

pub struct Profile(ColorProfile);

/// What colours a profile is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Space {
    Rgb,
    Gray,
    Cmyk,
}

impl Profile {
    pub fn space(&self) -> Option<Space> {
        match self.0.color_space {
            DataColorSpace::Rgb => Some(Space::Rgb),
            DataColorSpace::Gray => Some(Space::Gray),
            DataColorSpace::Cmyk => Some(Space::Cmyk),
            _ => None,
        }
    }
}

impl Described {
    /// Whether white is not the brightest there is.
    pub fn is_bright(&self) -> bool {
        matches!(
            self,
            Described::Coded {
                transfer: PQ | HLG,
                ..
            }
        )
    }

    pub fn profile(&self) -> Option<Profile> {
        let made = match self {
            Described::Nothing => return None,
            // Whoever wrote it may have meant to break this.
            Described::Icc(bytes) => {
                let read = || ColorProfile::new_from_slice(bytes).ok();
                catch_unwind(read).ok()??
            }
            Described::Coded {
                primaries,
                transfer,
            } => {
                let coded = CicpProfile {
                    color_primaries: CicpColorPrimaries::try_from(*primaries).ok()?,
                    transfer_characteristics: TransferCharacteristics::try_from(*transfer).ok()?,
                    matrix_coefficients: MatrixCoefficients::Identity,
                    full_range: true,
                };
                let made = ColorProfile::new_from_cicp(coded);
                made.red_trc.as_ref()?;
                made
            }
            Described::Curve { exponent, points } => {
                if !(0.1..=10.0).contains(exponent) {
                    return None;
                }
                let mut made = ColorProfile::new_srgb();
                if let Some(points) = points {
                    let point = |n: usize| moxcms::Chromaticity::new(points[n].0, points[n].1);
                    if points
                        .iter()
                        .any(|p| !(p.1 > 0.0 && p.0 >= 0.0 && p.0 + p.1 <= 1.0))
                    {
                        return None;
                    }
                    let colours = moxcms::ColorPrimaries {
                        red: point(1),
                        green: point(2),
                        blue: point(3),
                    };
                    made.update_rgb_colorimetry(point(0).to_xyyb(), colours);
                }
                let curve = ToneReprCurve::Parametric(vec![*exponent]);
                made.red_trc = Some(curve.clone());
                made.green_trc = Some(curve.clone());
                made.blue_trc = Some(curve);
                made.cicp = None;
                made
            }
        };
        Some(Profile(made))
    }
}

/// Makes rows of a picture what is seen.
pub struct Paint {
    from: Dots,
    how: How,
}

enum How {
    Same,
    Eight(Arc<Transform8BitExecutor>),
    Sixteen(Arc<Transform16BitExecutor>),
    Bright(Box<Bright>),
}

impl Paint {
    /// As it is if the two do not go together. Four colours for printing always need a profile.
    pub fn new(from: Dots, described: &Described) -> Paint {
        if described.is_bright() && matches!(from, Dots::Rgb16 | Dots::Rgba16) {
            let how = How::Bright(Box::new(Bright::new(described)));
            return Paint { from, how };
        }
        let how = described.profile().and_then(|p| Paint::through(from, &p));
        let how = how.unwrap_or(How::Same);
        Paint { from, how }
    }

    fn through(from: Dots, Profile(profile): &Profile) -> Option<How> {
        let to = ColorProfile::new_srgb();
        let (source, space) = match from {
            Dots::Rgb | Dots::Rgb16 => (Layout::Rgb, DataColorSpace::Rgb),
            Dots::Rgba | Dots::Rgba16 => (Layout::Rgba, DataColorSpace::Rgb),
            Dots::Gray | Dots::Gray16 => (Layout::Gray, DataColorSpace::Gray),
            Dots::GrayClear | Dots::GrayClear16 => (Layout::GrayAlpha, DataColorSpace::Gray),
            Dots::Cmyk => (Layout::Rgba, DataColorSpace::Cmyk),
            Dots::Bgr | Dots::Bgra => return None,
        };
        if profile.color_space != space {
            return None;
        }
        let target = if from.is_clear() {
            Layout::Rgba
        } else {
            Layout::Rgb
        };
        let options = TransformOptions::default();
        let make = || {
            let is_deep = matches!(
                from,
                Dots::Rgb16 | Dots::Rgba16 | Dots::Gray16 | Dots::GrayClear16
            );
            if is_deep {
                let made = profile.create_transform_16bit(source, &to, target, options);
                made.ok().map(How::Sixteen)
            } else {
                let made = profile.create_transform_8bit(source, &to, target, options);
                made.ok().map(How::Eight)
            }
        };
        catch_unwind(std::panic::AssertUnwindSafe(make)).ok()?
    }

    pub fn is_clear(&self) -> bool {
        self.from.is_clear()
    }

    /// Three or four bytes for each dot of `row`, in place of what is in `to`.
    pub fn row(&self, row: &[u8], to: &mut Vec<u8>) {
        let clear = self.is_clear();
        let part = if clear { 4 } else { 3 };
        to.clear();
        to.resize(row.len() / self.from.bytes() * part, 0);
        let shorts = |row: &[u8]| -> Vec<u16> {
            let pairs = row.as_chunks::<2>().0.iter();
            pairs.map(|p| u16::from_ne_bytes(*p)).collect()
        };
        match (&self.how, self.from) {
            (How::Eight(how), _) => {
                // The two are as long as each other wants them.
                let _ = how.transform(row, to);
            }
            (How::Sixteen(how), _) => {
                let from = shorts(row);
                let mut made = vec![0; to.len()];
                let _ = how.transform(&from, &mut made);
                less(&made, to);
            }
            (How::Bright(how), _) => {
                let from = shorts(row);
                for (from, to) in from.chunks_exact(part).zip(to.chunks_exact_mut(part)) {
                    let seen = how.seen([from[0], from[1], from[2]]);
                    to[..3].copy_from_slice(&seen);
                    if clear {
                        to[3] = (u32::from(from[3]) * 255).div_ceil(65_535) as u8;
                    }
                }
            }
            (How::Same, Dots::Bgr | Dots::Bgra) => return to.copy_from_slice(row),
            (How::Same, Dots::Rgb | Dots::Rgba) => to.copy_from_slice(row),
            (How::Same, Dots::Rgb16 | Dots::Rgba16) => less(&shorts(row), to),
            (How::Same, Dots::Gray) => {
                for (to, gray) in to.as_chunks_mut::<3>().0.iter_mut().zip(row) {
                    *to = [*gray; 3];
                }
            }
            (How::Same, Dots::Gray16) => {
                let from = shorts(row);
                for (to, gray) in to.as_chunks_mut::<3>().0.iter_mut().zip(from) {
                    *to = [eight(gray); 3];
                }
            }
            (How::Same, Dots::GrayClear) => {
                let dots = row.as_chunks::<2>().0.iter();
                for (to, [gray, seen]) in to.as_chunks_mut::<4>().0.iter_mut().zip(dots) {
                    *to = [*gray, *gray, *gray, *seen];
                }
            }
            (How::Same, Dots::GrayClear16) => {
                let from = shorts(row);
                let dots = from.as_chunks::<2>().0.iter();
                for (to, dot) in to.as_chunks_mut::<4>().0.iter_mut().zip(dots) {
                    let [gray, seen] = dot.map(eight);
                    *to = [gray, gray, gray, seen];
                }
            }
            // As much light as the four leave.
            (How::Same, Dots::Cmyk) => {
                let dots = row.as_chunks::<4>().0.iter();
                for (to, [c, m, y, k]) in to.as_chunks_mut::<3>().0.iter_mut().zip(dots) {
                    let left = |ink: u8| (u32::from(255 - ink) * u32::from(255 - k) + 127) / 255;
                    *to = [left(*c) as u8, left(*m) as u8, left(*y) as u8];
                }
            }
        }
        to.chunks_exact_mut(part).for_each(|dot| dot.swap(0, 2));
    }
}

fn eight(n: u16) -> u8 {
    ((u32::from(n) * 255 + 32_767) / 65_535) as u8
}

fn less(from: &[u16], to: &mut [u8]) {
    for (to, from) in to.iter_mut().zip(from) {
        *to = eight(*from);
    }
}

/// What is brighter than white, on a screen that has nothing brighter.
struct Bright {
    /// How bright each number is; plain white is 1.
    light: Vec<f32>,
    /// From the colours of the file to those of sRGB.
    colours: [[f32; 3]; 3],
    /// And how bright each of those is to be written.
    written: Vec<u8>,
}

/// What white is as bright as in such a file: <https://www.itu.int/pub/R-REP-BT.2408>
const WHITE: f32 = 203.0;
/// From here on it gets less bright than it is, so that there is a difference still up to the brightest.
const KNEE: f32 = 0.8;

impl Bright {
    fn new(described: &Described) -> Bright {
        let Described::Coded {
            primaries,
            transfer,
        } = *described
        else {
            unreachable!("only those are bright");
        };
        let light = (0..=u16::MAX).map(|n| {
            let n = f32::from(n) / 65_535.0;
            if transfer == PQ {
                pq(n) / WHITE
            } else {
                // Its white is at 75 %.
                hlg(n) / hlg(0.75)
            }
        });
        let written = (0..=4_095).map(|n| {
            let n = n as f32 / 4_095.0;
            let n = if n <= 0.003_130_8 {
                n * 12.92
            } else {
                1.055 * n.powf(1.0 / 2.4) - 0.055
            };
            (n * 255.0 + 0.5) as u8
        });
        Bright {
            light: light.collect(),
            // <https://www.itu.int/pub/R-REP-BT.2087>, and the same of P3 with the white of a screen.
            colours: match primaries {
                9 => [
                    [1.6605, -0.5876, -0.0728],
                    [-0.1246, 1.1329, -0.0083],
                    [-0.0182, -0.1006, 1.1187],
                ],
                12 => [
                    [1.2249, -0.2247, 0.0],
                    [-0.0420, 1.0419, 0.0],
                    [-0.0197, -0.0786, 1.0979],
                ],
                _ => [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            },
            written: written.collect(),
        }
    }

    fn seen(&self, dot: [u16; 3]) -> [u8; 3] {
        let is = dot.map(|n| self.light[usize::from(n)]);
        let is = self
            .colours
            .map(|row| (row[0] * is[0] + row[1] * is[1] + row[2] * is[2]).max(0.0));
        // All three by the same, so that the colour stays.
        let most = is[0].max(is[1]).max(is[2]);
        let by = if most > KNEE {
            let over = (most - KNEE) / (1.0 - KNEE);
            (KNEE + (1.0 - KNEE) * over / (1.0 + over)) / most
        } else {
            1.0
        };
        is.map(|n| self.written[((n * by).min(1.0) * 4_095.0 + 0.5) as usize])
    }
}

/// In candela for a square metre: <https://www.itu.int/rec/R-REC-BT.2100>
fn pq(n: f32) -> f32 {
    let (m1, m2) = (0.159_301_76, 78.843_75);
    let (c1, c2, c3) = (0.835_937_5, 18.851_563, 18.6875);
    let n = n.powf(1.0 / m2);
    10_000.0 * ((n - c1).max(0.0) / (c2 - c3 * n)).powf(1.0 / m1)
}

fn hlg(n: f32) -> f32 {
    let (a, b, c) = (0.178_832_77, 0.284_668_92, 0.559_910_7);
    if n <= 0.5 {
        n * n / 3.0
    } else {
        (((n - c) / a).exp() + b) / 12.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(from: Dots, described: &Described, dot: &[u8]) -> Vec<u8> {
        let mut to = Vec::new();
        Paint::new(from, described).row(dot, &mut to);
        to
    }

    fn near(is: &[u8], to: &[u8]) {
        let same = is.iter().zip(to).all(|(a, b)| a.abs_diff(*b) <= 4);
        assert!(same && is.len() == to.len(), "{is:?} and not {to:?}");
    }

    fn icc(profile: &ColorProfile) -> Described {
        Described::Icc(profile.encode().unwrap())
    }

    #[test]
    fn without_a_word_on_them_the_colours_are_as_they_are() {
        for bad in [
            Described::Nothing,
            Described::Icc(vec![]),
            Described::Icc(vec![0xFF; 4_000]),
            Described::Coded {
                primaries: 200,
                transfer: 200,
            },
            Described::Coded {
                primaries: 2,
                transfer: 2,
            },
            Described::Curve {
                exponent: f32::NAN,
                points: None,
            },
        ] {
            assert_eq!(one(Dots::Rgb, &bad, &[1, 2, 3]), [3, 2, 1], "{bad:?}");
            assert_eq!(one(Dots::Rgba, &bad, &[1, 2, 3, 4]), [3, 2, 1, 4]);
            assert_eq!(one(Dots::Bgra, &bad, &[1, 2, 3, 4]), [1, 2, 3, 4]);
            assert_eq!(one(Dots::Gray, &bad, &[9]), [9; 3]);
            assert_eq!(one(Dots::Cmyk, &bad, &[0, 0, 255, 0]), [0, 255, 255]);
            assert_eq!(one(Dots::Cmyk, &bad, &[0, 0, 0, 255]), [0, 0, 0]);
            let deep: Vec<u8> = [65_535_u16, 257, 0].map(u16::to_ne_bytes).concat();
            assert_eq!(one(Dots::Rgb16, &bad, &deep), [0, 1, 255]);
        }
    }

    #[test]
    fn a_profile_that_is_broken_off_does_no_harm() {
        let whole = ColorProfile::new_display_p3().encode().unwrap();
        for n in (0..whole.len()).step_by(7) {
            let is = one(
                Dots::Rgb,
                &Described::Icc(whole[..n].to_vec()),
                &[90, 90, 90],
            );
            assert_eq!(is.len(), 3);
        }
    }

    #[test]
    fn the_same_colour_in_other_words_is_seen_the_same() {
        // A red that both have, as each writes it.
        let p3 = [234_u8, 51, 35];
        for described in [
            icc(&ColorProfile::new_display_p3()),
            Described::Coded {
                primaries: 12,
                transfer: 13,
            },
        ] {
            near(&one(Dots::Rgb, &described, &p3), &[0, 0, 255]);
            let clear = [p3[0], p3[1], p3[2], 77];
            near(&one(Dots::Rgba, &described, &clear), &[0, 0, 255, 77]);
            let deep: Vec<u8> = p3.map(|n| (u16::from(n) * 257).to_ne_bytes()).concat();
            near(&one(Dots::Rgb16, &described, &deep), &[0, 0, 255]);
        }
        let same = icc(&ColorProfile::new_srgb());
        for dot in [[0, 0, 0], [255, 255, 255], [12, 130, 240]] {
            let mut to = dot;
            to.reverse();
            near(&one(Dots::Rgb, &same, &dot), &to);
        }
        // Half the light, by a curve without the straight part.
        let curve = Described::Curve {
            exponent: 1.0,
            points: None,
        };
        near(&one(Dots::Rgb, &curve, &[128, 128, 128]), &[188; 3]);
        let points = Some([(0.3127, 0.329), (0.68, 0.32), (0.265, 0.69), (0.15, 0.06)]);
        let wide = Described::Curve {
            exponent: 2.2,
            points,
        };
        near(&one(Dots::Rgb, &wide, &p3), &[0, 0, 255]);
        let gray = icc(&ColorProfile::new_gray_with_gamma(1.0));
        near(&one(Dots::Gray, &gray, &[128]), &[188; 3]);
        // One for other colours than there are.
        assert_eq!(one(Dots::Rgb, &gray, &[1, 2, 3]), [3, 2, 1]);
        assert_eq!(one(Dots::Gray, &same, &[5]), [5; 3]);
    }

    #[test]
    fn what_is_brighter_than_white_is_white_and_the_rest_is_not_dark() {
        for (transfer, white) in [(PQ, 38_054_u16), (HLG, 49_151)] {
            let described = Described::Coded {
                primaries: 9,
                transfer,
            };
            let gray = |n: u16| {
                let row = [n; 3].map(u16::to_ne_bytes).concat();
                let is = one(Dots::Rgb16, &described, &row);
                assert!(is[0].abs_diff(is[2]) <= 1, "{is:?}");
                is[0]
            };
            assert_eq!(gray(0), 0);
            assert!((225..=250).contains(&gray(white)), "{}", gray(white));
            assert!(gray(65_535) >= 250);
            let half = gray(white / 4 * 3);
            assert!((70..=190).contains(&half), "{half}");
            let steps: Vec<u8> = (0..=255).map(|n| gray(n * 257)).collect();
            assert!(steps.is_sorted());
        }
    }
}
