//! 磁盘空间: what takes up a drive or a folder.
#![cfg(windows)]
#![deny(unsafe_code)]

pub mod desktop;
pub mod guard;
mod panel;

pub use panel::DiskSpace;
