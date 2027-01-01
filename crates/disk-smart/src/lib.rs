//! What a disk says of its own health (docs/disk-health-design.md).
//!
//! - [`ask`]: every question that is put to a disk. Nothing else can be asked, none needs administrator rights, and none
//!   writes.
//! - [`nvme`] and [`ata`]: what the answers mean. They touch no device.
//! - [`verdict`]: what is to be said of a disk that answered so.
//! - [`worker`]: a process that asks one disk and ends, and the one that waits for it, no longer than it is told to.
#![cfg(windows)]

pub mod ask;
pub mod ata;
pub mod nvme;
pub mod verdict;
pub mod worker;
