//! How warm the processor is. Windows says it to nobody without a driver, so there is one, PawnIO, which a person agrees to
//! once; and as only an administrator may ask that, there is a small service of ours between it and the window, which does
//! nothing but say the temperature (SPEC-ADAPTATIONS.md C19).
//!
//! [`sensor`] makes degrees of what the processor says, [`driver`] asks it, [`service`] says it to whoever listens, and
//! [`setup`] puts all of that into place and takes it away again: these run with the rights of the system or of an
//! administrator, in a program of their own (`system-monitor-reader.exe`). [`client`] listens, [`ask`] has the person agree:
//! these are the window's, with no rights but the person's.

pub mod ask;
pub mod client;
#[allow(unsafe_code)]
pub mod driver;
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

/// What was said once: a mark with the version of this form, what kind of answer it is, and the temperature in tenths of a
/// degree.
pub const LONG: usize = 8;
const MARK: [u8; 4] = *b"FTR1";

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
    pub fn written(self) -> [u8; LONG] {
        let (kind, degrees) = match self {
            Said::Degrees(tenths) => (0, tenths),
            Said::NotProvided => (1, 0),
            Said::NoDriver => (2, 0),
            Said::Unreasonable => (3, 0),
        };
        let [low, high] = degrees.to_le_bytes();
        let [a, b, c, d] = MARK;
        [a, b, c, d, kind, 0, low, high]
    }

    /// None of what is not in this form, as from a service of another version.
    pub fn read(from: [u8; LONG]) -> Option<Said> {
        let [a, b, c, d, kind, _, low, high] = from;
        if [a, b, c, d] != MARK {
            return None;
        }
        match kind {
            0 => Some(Said::Degrees(i16::from_le_bytes([low, high]))),
            1 => Some(Said::NotProvided),
            2 => Some(Said::NoDriver),
            3 => Some(Said::Unreasonable),
            _ => None,
        }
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
            assert_eq!(Said::read(said.written()), Some(said));
        }
        let mut another = Said::Degrees(400).written();
        another[3] = b'2';
        assert_eq!(Said::read(another), None);
        let mut unknown = Said::Degrees(400).written();
        unknown[4] = 9;
        assert_eq!(Said::read(unknown), None);
        assert_eq!(Said::read([0; LONG]), None);
    }
}
