//! 硬盘健康, a FinalTools plug-in: what each disk says of its own health, and what to do about it.
//!
//! `disk-smart` asks the disks, by a process of its own for each, and says what the answers mean. [`panel`] is what the
//! person sees, and [`desktop`] what Windows is asked for besides. Nothing is kept: what was read ends with the panel.
#![cfg(windows)]
#![deny(unsafe_code)]

mod desktop;
mod panel;

pub use panel::DiskHealth;
