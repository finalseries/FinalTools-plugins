//! How warm the processor is. Windows says it to nobody without a driver, so there is one, PawnIO, which a person agrees to
//! once; and as only an administrator may ask that, there is a small service of ours between it and the window, which does
//! nothing but say the temperature (SPEC-ADAPTATIONS.md C19).
//!
//! [`sensor`] makes degrees of what the processor says, [`driver`] asks it, [`service`] says it to whoever listens, and
//! [`setup`] puts all of that into place and takes it away again, in the order [`plan`] has: these run with the rights of the system or of an
//! administrator, in a program of their own (`system-monitor-reader.exe`). [`client`] listens, [`ask`] has the person agree:
//! these are the window's, with no rights but the person's.

pub mod ask;
pub mod client;
#[allow(unsafe_code)]
pub mod driver;
pub mod plan;
pub mod sensor;
#[allow(unsafe_code)]
pub mod service;
#[allow(unsafe_code)]
pub mod setup;
#[allow(unsafe_code)]
pub(crate) mod sys;

/// Of the service. Not shown to anybody but in the list of services.
pub const SERVICE: &str = "FinalToolsSystemMonitorReader";
/// It is written to by the service alone, and nothing is ever read from it there.
pub const PIPE: &str = r"\\.\pipe\FinalTools.SystemMonitor.Reader";
/// The program that is packed beside the plug-in's.
pub const PROGRAM: &str = "system-monitor-reader.exe";
/// Which one of these it is, written down where it is put into place. One that is there is not replaced without the person,
/// so whoever changes what it says or does counts this up. A window takes a lower one for none at all: the person is asked as
/// where there is none, and it is replaced. 0.2.0's has no number.
pub const EDITION: u32 = 1;

/// What was said once: a mark with the version of this form, what kind of answer it is, the temperature in tenths of a
/// degree, and when that was measured, as [`sys::ticks`] has it: what waited in the pipe is not new when it is read.
pub const LONG: usize = 16;
const MARK: [u8; 4] = *b"FTR2";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    /// In tenths of a degree.
    Degrees(i16),
    /// This processor has nothing that measures, or none this program knows.
    NotProvided,
    /// The driver is not there, or does not answer.
    NoDriver,
    /// It answered with what cannot be.
    Unreasonable,
}

impl Said {
    pub fn written(self, at: u64) -> [u8; LONG] {
        let (kind, degrees) = match self {
            Said::Degrees(tenths) => (0, tenths),
            Said::NotProvided => (1, 0),
            Said::NoDriver => (2, 0),
            Said::Unreasonable => (3, 0),
        };
        let mut all = [0; LONG];
        all[..4].copy_from_slice(&MARK);
        all[4] = kind;
        all[6..8].copy_from_slice(&degrees.to_le_bytes());
        all[8..].copy_from_slice(&at.to_le_bytes());
        all
    }

    /// None of what is not in this form, as from a service of another version.
    pub fn read(from: [u8; LONG]) -> Option<(Said, u64)> {
        let [a, b, c, d, kind, _, low, high, at @ ..] = from;
        if [a, b, c, d] != MARK {
            return None;
        }
        let said = match kind {
            0 => Said::Degrees(i16::from_le_bytes([low, high])),
            1 => Said::NotProvided,
            2 => Said::NoDriver,
            3 => Said::Unreasonable,
            _ => return None,
        };
        Some((said, u64::from_le_bytes(at)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_said_is_understood_and_nothing_else_is() {
        for said in [
            Said::Degrees(-125),
            Said::Degrees(873),
            Said::NotProvided,
            Said::NoDriver,
            Said::Unreasonable,
        ] {
            let at = u64::MAX - 7;
            assert_eq!(Said::read(said.written(at)), Some((said, at)));
        }
        let mut another = Said::Degrees(400).written(1);
        another[3] = b'3';
        assert_eq!(Said::read(another), None);
        // Two of the first form, which had no time and was half as long, are not one of this.
        let mut two = [0; LONG];
        for half in [0, 8] {
            two[half..half + 4].copy_from_slice(b"FTR1");
            two[half + 6] = 90;
        }
        assert_eq!(Said::read(two), None);
        let mut unknown = Said::Degrees(400).written(1);
        unknown[4] = 9;
        assert_eq!(Said::read(unknown), None);
        assert_eq!(Said::read([0; LONG]), None);
    }
}
