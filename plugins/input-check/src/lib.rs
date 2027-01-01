//! 键鼠手柄检测: shows in FinalTools' panel whether a keyboard, a mouse and a gamepad work.
//!
//! [`ear`] and [`pads`] listen, each on a thread of its own, and only while the test has the keyboard. They write what they hear
//! into [`state`], which finds the faults; [`say`] has the words for them and [`view`] draws it. With the panel closed nothing
//! runs, and nothing that was pressed is written down anywhere.

pub mod keys;
pub mod say;
pub mod state;

mod book;
#[path = "../../../shared/mail.rs"]
mod mail;

#[cfg(windows)]
mod ear;
#[cfg(windows)]
mod hid;
#[cfg(windows)]
mod pads;

#[cfg(windows)]
pub mod app;
#[cfg(windows)]
mod demo;
#[cfg(windows)]
mod svg;
#[cfg(windows)]
mod theme;
#[cfg(windows)]
mod view;
#[cfg(windows)]
mod win;
