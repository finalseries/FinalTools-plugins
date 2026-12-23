//! What a monitor says of itself in its EDID, the block of data it hands to the graphics card: the first 128 bytes, and
//! the CEA extension after them for its HDR.

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Spec {
    /// The maker's three letters.
    pub maker: Option<String>,
    /// Its picture in millimetres.
    pub size: Option<(u32, u32)>,
    /// Its own resolution.
    pub native: Option<(u32, u32)>,
    pub year: Option<u32>,
    /// The brightest it says it gets with HDR, in nits.
    pub nits: Option<u32>,
}

const BLOCK: usize = 128;

/// None for what is no EDID. A part of it that makes no sense is left out.
pub fn read(all: &[u8]) -> Option<Spec> {
    let first = all.get(..BLOCK)?;
    if first[..8] != [0, 255, 255, 255, 255, 255, 255, 0] {
        return None;
    }
    let code = u16::from_be_bytes([first[8], first[9]]);
    let letter = |by: u32| (code >> by) as u8 & 31;
    let letters = [letter(10), letter(5), letter(0)];
    let maker = letters.iter().all(|l| (1..=26).contains(l));
    // The first timing is the one it is made for, and tells the size to the millimetre. The other place for the size has
    // centimetres, and is 0 for a projector.
    let timing = Some(&first[54..72]).filter(|t| t[0] != 0 || t[1] != 0);
    let pair = |low: [u8; 2], high: u8| {
        let wide = u32::from(low[0]) | u32::from(high >> 4) << 8;
        let tall = u32::from(low[1]) | u32::from(high & 15) << 8;
        Some((wide, tall)).filter(|(w, t)| *w > 0 && *t > 0)
    };
    let (wide, tall) = (u32::from(first[21]) * 10, u32::from(first[22]) * 10);
    let rough = Some((wide, tall)).filter(|(w, t)| *w > 0 && *t > 0);
    let fine = timing.and_then(|t| pair([t[12], t[13]], t[14]));
    // Some put the shape, such as 16 by 9, in the place of the size.
    let near = |(w, _): &(u32, u32)| rough.is_none_or(|(r, _)| w.abs_diff(r) <= 20);
    Some(Spec {
        maker: maker.then(|| letters.iter().map(|l| (b'@' + l) as char).collect()),
        size: fine.filter(near).or(rough),
        native: timing.and_then(|t| {
            // Both numbers are cut in the same way as the size, but each beside its own high part.
            let part = |low: u8, high: u8| u32::from(low) | u32::from(high >> 4) << 8;
            let (wide, tall) = (part(t[2], t[4]), part(t[5], t[7]));
            // An interlaced one has half its lines.
            let tall = if t[17] & 0x80 != 0 { tall * 2 } else { tall };
            Some((wide, tall)).filter(|(w, t)| *w > 0 && *t > 0)
        }),
        // With no week but this one, it is the year of the model and not of this monitor.
        year: (first[17] > 0 && first[16] != 0xFF).then_some(1990 + u32::from(first[17])),
        nits: all[BLOCK..].as_chunks().0.iter().find_map(nits),
    })
}

/// From the block for HDR in a CEA extension.
fn nits(block: &[u8; BLOCK]) -> Option<u32> {
    const CEA: u8 = 2;
    const EXTENDED: u8 = 7;
    const HDR: u8 = 6;
    let end = usize::from(block[2]).min(BLOCK - 1);
    if block[0] != CEA || end < 4 {
        return None;
    }
    let mut rest = &block[4..end];
    while let [head, after @ ..] = rest {
        let data = after.get(..usize::from(head & 31))?;
        if let (EXTENDED, [HDR, _, _, brightest, ..]) = (head >> 5, data) {
            let nits = 50.0 * 2f64.powf(f64::from(*brightest) / 32.0);
            return (*brightest > 0).then(|| nits.round() as u32);
        }
        rest = &after[data.len()..];
    }
    None
}

impl Spec {
    /// The way from corner to corner in inches, as it is sold: `27`, `23.8`.
    pub fn inches(&self) -> Option<String> {
        let (wide, tall) = self.size?;
        let inches = f64::from(wide * wide + tall * tall).sqrt() / 25.4;
        let text = format!("{inches:.1}");
        Some(text.strip_suffix(".0").unwrap_or(&text).to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An ASUS XG27ACS on HDMI, with its serial number taken out.
    const XG27ACS: &str = "\
        00FFFFFFFFFFFF0006B3FE27000000001C210103803C22782AF180AD5046A5240C5054BFCF00D1C0714F81C081408180\
        9500B3000101565E00A0A0A029503020350055502100001A000000FD0030901EE149000A202020202020000000FC0058\
        4732374143530A2020202020000000FF0000000000000000000000000000024A020347F151010302121113041F903F20\
        21224061605C2309170783010000E200EA68030C0010003844086DD85DC401788003000000000000E305C000E30F00C0\
        E6060501666625E79C00A0A0A024503020680455502100001A6FC200A0A0A055503020350055502100001A";

    fn bytes(hex: &str) -> Vec<u8> {
        let digits: Vec<u32> = hex.chars().filter_map(|c| c.to_digit(16)).collect();
        let mut all: Vec<u8> = digits.chunks(2).map(|p| (p[0] * 16 + p[1]) as u8).collect();
        all.resize(all.len().next_multiple_of(BLOCK), 0);
        all
    }

    #[test]
    fn a_monitor_says_what_it_is() {
        let spec = read(&bytes(XG27ACS)).unwrap();
        assert_eq!(spec.maker.as_deref(), Some("AUS"));
        assert_eq!(spec.native, Some((2560, 1440)));
        assert_eq!(spec.size, Some((597, 336)));
        assert_eq!(spec.inches().as_deref(), Some("27"));
        assert_eq!((spec.year, spec.nits), (Some(2023), Some(456)));
        let one = Spec {
            size: Some((527, 296)),
            ..Spec::default()
        };
        assert_eq!(one.inches().as_deref(), Some("23.8"));
    }

    #[test]
    fn what_makes_no_sense_is_left_out() {
        assert_eq!(read(&[]), None);
        assert_eq!(read(&[0; BLOCK]), None);
        let mut all = bytes(XG27ACS);
        // The shape in the place of the size: the centimetres are taken.
        (all[66], all[67], all[68]) = (160, 90, 0);
        assert_eq!(read(&all).unwrap().size, Some((600, 340)));
        // The year of the model in the place of the monitor's own.
        all[16] = 0xFF;
        assert_eq!(read(&all).unwrap().year, None);
        all[8..128].fill(0);
        let nothing = Spec {
            nits: Some(456),
            ..Spec::default()
        };
        assert_eq!(read(&all), Some(nothing));
        // Whatever the extension says of its lengths, only what is there is read.
        for at in 128..all.len() {
            for wrong in [0, 0x7f, 0xe6, 0xff] {
                let mut all = all.clone();
                all[at] = wrong;
                read(&all);
            }
        }
        assert_eq!(read(&all[..128]), Some(Spec::default()));
    }
}
