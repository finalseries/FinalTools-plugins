//! From what a processor says of itself to degrees. Only what its maker has written down is used, and only read.

use super::Said;

/// Who made it, and which it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Model {
    pub maker: Maker,
    pub family: u32,
    pub name: String,
    /// It measures the whole of itself and not only each core (`CPUID.06H:EAX[6]`).
    pub has_package: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Maker {
    Intel,
    Amd,
    Other,
}

#[cfg(target_arch = "x86_64")]
pub fn model() -> Model {
    use std::arch::x86_64::__cpuid;
    let first = __cpuid(0);
    let maker = [first.ebx, first.edx, first.ecx].map(u32::to_le_bytes);
    let maker = match maker.concat().as_slice() {
        b"GenuineIntel" => Maker::Intel,
        b"AuthenticAMD" => Maker::Amd,
        _ => Maker::Other,
    };
    let has_package = first.eax >= 6 && __cpuid(6).eax & (1 << 6) != 0;
    let mut name = Vec::new();
    if __cpuid(0x8000_0000).eax >= 0x8000_0004 {
        for leaf in 0x8000_0002..=0x8000_0004 {
            let part = __cpuid(leaf);
            for word in [part.eax, part.ebx, part.ecx, part.edx] {
                name.extend(word.to_le_bytes());
            }
        }
    }
    let end = name.iter().position(|b| *b == 0).unwrap_or(name.len());
    Model {
        maker,
        family: family(__cpuid(1).eax),
        name: String::from_utf8_lossy(&name[..end]).trim().to_owned(),
        has_package,
    }
}

/// The base family, and what is added to it when that is not enough.
fn family(signature: u32) -> u32 {
    match signature >> 8 & 0xf {
        0xf => 0xf + (signature >> 20 & 0xff),
        base => base,
    }
}

/// Registers of Intel's (Software Developer's Manual, volume 4): how far the package is below the most it bears, and how
/// much that is.
pub const PACKAGE_STATUS: u64 = 0x1b1;
pub const TARGET: u64 = 0x1a2;

/// Of AMD's families 17h to 1Ah: the temperature the fans go by (`THM_TCON_CUR_TMP`).
pub const CONTROL: u64 = 0x0005_9800;

pub fn of_intel(status: u64, target: u64) -> Said {
    let most = target >> 16 & 0xff;
    let below = status >> 16 & 0x7f;
    // The most is about a hundred degrees with all of them.
    if !(50..=130).contains(&most) {
        return Said::Unreasonable;
    }
    reasonable((most as i64 - below as i64) * 10)
}

/// Eighths of a degree in the upper eleven bits. With either of two marks they are counted from 49 degrees below zero.
pub fn of_amd(control: u64, name: &str) -> Said {
    let eighths = (control >> 21 & 0x7ff) as i64;
    let is_low = control & (1 << 19) != 0 || control >> 16 & 3 == 3;
    let from = if is_low { 490 } else { 0 };
    reasonable(eighths * 10 / 8 - from - added(name) * 10)
}

/// Some of the first ones say more than it is, so that the fans of all turn alike. It is known by how much.
fn added(name: &str) -> i64 {
    let of = [
        ("Ryzen 5 1600X", 20),
        ("Ryzen 7 1700X", 20),
        ("Ryzen 7 1800X", 20),
        ("Ryzen 7 2700X", 10),
        ("Ryzen Threadripper 19", 27),
        ("Ryzen Threadripper 29", 27),
    ];
    of.iter()
        .find(|(part, _)| name.contains(part))
        .map_or(0, |(_, more)| *more)
}

/// In tenths.
fn reasonable(tenths: i64) -> Said {
    match i16::try_from(tenths) {
        Ok(tenths) if (-400..=1300).contains(&tenths) => Said::Degrees(tenths),
        _ => Said::Unreasonable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intels_is_counted_down_from_the_most() {
        // 100 degrees at most, and 55 below that.
        assert_eq!(
            of_intel(55 << 16 | 0x8000_0000, 100 << 16),
            Said::Degrees(450)
        );
        assert_eq!(of_intel(0, 100 << 16), Said::Degrees(1000));
        // A virtual machine says nothing but zeros.
        assert_eq!(of_intel(0, 0), Said::Unreasonable);
        assert_eq!(of_intel(u64::MAX, 255 << 16), Said::Unreasonable);
    }

    #[test]
    fn amds_is_in_eighths_from_one_of_two_places() {
        let of = |degrees: u64| (degrees * 8) << 21;
        assert_eq!(of_amd(of(60), "AMD Ryzen 9 7950X"), Said::Degrees(600));
        assert_eq!(of_amd(of(100) | 1 << 19, ""), Said::Degrees(510));
        assert_eq!(of_amd(of(100) | 3 << 16, ""), Said::Degrees(510));
        assert_eq!(of_amd(of(100) | 2 << 16, ""), Said::Degrees(1000));
        let old = "AMD Ryzen 7 1700X Eight-Core Processor";
        assert_eq!(of_amd(of(60), old), Said::Degrees(400));
        assert_eq!(of_amd(0x7ff << 21, ""), Said::Unreasonable);
    }

    #[test]
    fn a_family_may_need_both_parts() {
        // Of the twelfth generation of Intel's, and of a Zen 4.
        assert_eq!(family(0x0009_0672), 6);
        assert_eq!(family(0x00a6_0f12), 0x19);
    }

    #[test]
    fn this_computers_processor_has_a_name() {
        assert!(!model().name.is_empty());
    }
}
