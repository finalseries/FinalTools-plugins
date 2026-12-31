//! What this computer and its processes are doing (03). [`hub`] has it read at the interval of the settings; what each
//! value means is in the module that reads it.

pub mod cards;
pub mod computer;
pub mod details;
pub mod disks;
pub mod hub;
pub mod identity;
pub mod lately;
pub mod outside;
pub mod processes;
pub mod program;
pub mod rate;
#[allow(unsafe_code)]
pub mod sys;
pub mod traffic;

use crate::source::Lack;

/// All readings go through here, by the name of their source: a build for tests can have each of them fail.
#[cfg(not(feature = "trial"))]
pub(crate) fn read<T>(
    _: &'static str,
    _: &str,
    read: impl FnOnce() -> Result<T, Lack>,
) -> Result<T, Lack> {
    read()
}

#[cfg(feature = "trial")]
pub(crate) fn read<T: Counters>(
    name: &'static str,
    of: &str,
    read: impl FnOnce() -> Result<T, Lack>,
) -> Result<T, Lack> {
    crate::trial::meddle(name, of, read)
}

/// The numbers in a reading that count up, for a test to set them wrong. One that has none is refused as a whole then.
#[cfg(feature = "trial")]
pub trait Counters {
    fn counters(&mut self) -> Vec<&mut u64>;
}
