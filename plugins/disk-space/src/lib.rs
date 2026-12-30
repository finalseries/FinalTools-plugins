//! 磁盘空间, a FinalTools plug-in: what takes up a drive or a folder, and a way to the recycle bin for what is not needed.
//!
//! `disk-scan` reads the folders, [`guard`] says what may be moved, [`desktop`] is what Windows is asked for, and [`panel`] is
//! what the person sees. Nothing is kept: a scan ends with its panel.
#![cfg(windows)]
#![deny(unsafe_code)]

pub mod desktop;
pub mod guard;
mod panel;

pub use panel::DiskSpace;
