//! 分镜速写板: storyboards drawn with a pen, shot by shot, on pages that are copied as pictures.
#![deny(unsafe_code)]

#[cfg(windows)]
pub mod app;
pub mod board;
#[cfg(windows)]
#[allow(unsafe_code)]
mod clip;
#[cfg(windows)]
mod desk;
mod export;
mod file;
mod icons;
mod ink;
#[path = "../../../shared/mail.rs"]
mod mail;
mod marks;
#[cfg(windows)]
#[allow(unsafe_code)]
mod pen;
mod prompt;
mod sheet;
mod store;
#[allow(dead_code)]
mod theme;
