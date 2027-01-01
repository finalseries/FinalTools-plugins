//! The health log of NVMe (log page 02h), by the NVM Express Base Specification.

/// Bits of [`Health::warning`].
pub const SPARE_LOW: u8 = 1;
pub const TEMPERATURE: u8 = 1 << 1;
pub const UNRELIABLE: u8 = 1 << 2;
pub const READ_ONLY: u8 = 1 << 3;
pub const BACKUP_FAILED: u8 = 1 << 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Health {
    /// What the disk itself warns of, in bits.
    pub warning: u8,
    /// In degrees Celsius. None when it says none.
    pub temperature: Option<i32>,
    /// What is left of the spare blocks, and from where on that is too little, in percent. None when it cannot be: more than
    /// all of it.
    pub spare: Option<(u8, u8)>,
    /// How much of the life its maker expects is used, in percent. It may be above 100; 255 is everything above 254.
    pub used: u8,
    /// In thousands of 512 bytes, rounded up.
    pub units_read: u128,
    pub units_written: u128,
    pub power_cycles: u128,
    pub hours: u128,
    pub unsafe_shutdowns: u128,
    pub media_errors: u128,
    pub log_entries: u128,
}

/// None when it cannot be a health log: too short, or the same byte all over.
pub fn health(log: &[u8]) -> Option<Health> {
    let log: &[u8; 512] = log.try_into().ok()?;
    if log.iter().all(|b| *b == log[0]) {
        return None;
    }
    let big = |at: usize| u128::from_le_bytes(std::array::from_fn(|i| log[at + i]));
    let kelvin = u16::from_le_bytes([log[1], log[2]]);
    Some(Health {
        warning: log[0],
        temperature: (200..=500)
            .contains(&kelvin)
            .then(|| i32::from(kelvin) - 273),
        spare: (log[3] <= 100 && log[4] <= 100).then_some((log[3], log[4])),
        used: log[5],
        units_read: big(32),
        units_written: big(48),
        power_cycles: big(112),
        hours: big(128),
        unsafe_shutdowns: big(144),
        media_errors: big(160),
        log_entries: big(176),
    })
}

/// From where on a disk is too hot by its own account, and from where on so hot that it may be harmed, in degrees Celsius, in
/// a `STORAGE_TEMPERATURE_DATA_DESCRIPTOR`.
pub fn limits(of: &[u8]) -> (Option<i32>, Option<i32>) {
    let word = |at: usize| Some(u32::from_le_bytes(*of.get(at..)?.first_chunk()?) as usize);
    // Its version, which is its length with one sensor, and the length it has with all of them, of 16 bytes each.
    let whole = || {
        let sensors = usize::from(u16::from_le_bytes([*of.get(12)?, *of.get(13)?]));
        let (own, all) = (word(0)?, word(4)?);
        Some(own == 40 && sensors > 0 && all == 24 + 16 * sensors && all <= of.len())
    };
    if whole() != Some(true) {
        return (None, None);
    }
    let at = |at: usize| {
        let degrees = i16::from_le_bytes(*of.get(at..)?.first_chunk()?);
        // What is none is written as 0, or as the least there is.
        (20..=200).contains(&degrees).then_some(degrees.into())
    };
    (at(10), at(8))
}

/// In bytes. None when that is more than can be counted.
pub fn bytes(units: u128) -> Option<u128> {
    units.checked_mul(512_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made up, with the fields where a real one has them.
    fn log() -> [u8; 512] {
        let mut log = [0; 512];
        log[1..3].copy_from_slice(&314_u16.to_le_bytes());
        (log[3], log[4], log[5]) = (100, 10, 105);
        for (at, n) in [
            (32, 64_000_000_u128),
            (48, 36_000_000),
            (112, 1285),
            (128, 8632),
            (144, 12),
        ] {
            log[at..at + 16].copy_from_slice(&n.to_le_bytes());
        }
        log
    }

    #[test]
    fn the_fields_are_where_the_standard_has_them() {
        let of = health(&log()).unwrap();
        assert_eq!(of.temperature, Some(41));
        // Used up more than expected, and no warning: it has not failed.
        assert_eq!((of.warning, of.spare, of.used), (0, Some((100, 10)), 105));
        assert_eq!(
            (of.power_cycles, of.hours, of.unsafe_shutdowns),
            (1285, 8632, 12)
        );
        assert_eq!((of.media_errors, of.log_entries), (0, 0));
        assert_eq!(bytes(of.units_read), Some(32_768_000_000_000));
        assert_eq!(bytes(u128::MAX), None);
    }

    #[test]
    fn what_cannot_be_a_log_is_none() {
        assert_eq!(health(&[0; 512]), None);
        assert_eq!(health(&[0xff; 512]), None);
        assert_eq!(health(&log()[..511]), None);
        let mut odd = log();
        (odd[0], odd[3]) = (READ_ONLY, 101);
        // One field that cannot be does not take the warning with it.
        let odd = health(&odd).unwrap();
        assert_eq!((odd.warning, odd.spare), (READ_ONLY, None));
    }

    #[test]
    fn the_limits_are_those_the_disk_has() {
        let mut of = [0; 40];
        (of[0], of[4], of[8], of[10], of[12]) = (40, 40, 85, 82, 1);
        assert_eq!(limits(&of), (Some(82), Some(85)));
        of[8..12].copy_from_slice(&[0, 0x80, 0, 0]);
        assert_eq!(limits(&of), (None, None));
        (of[8], of[9], of[10]) = (85, 0, 30);
        for (at, wrong) in [(0, 0), (4, 41), (12, 2), (12, 0)] {
            let mut odd = of;
            odd[at] = wrong;
            assert_eq!(limits(&odd), (None, None));
        }
        assert_eq!(limits(&of[..39]), (None, None));
        let mut bare = [0; 12];
        bare[10] = 30;
        assert_eq!(limits(&bare), (None, None));
    }

    #[test]
    fn a_temperature_that_is_none_is_not_absolute_zero() {
        let mut of = log();
        of[1..3].fill(0);
        assert_eq!(health(&of).unwrap().temperature, None);
    }
}
