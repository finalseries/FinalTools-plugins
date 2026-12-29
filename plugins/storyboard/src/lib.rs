//! 分镜速写板: storyboards drawn with a pen, shot by shot, on pages that are copied as pictures.
#![deny(unsafe_code)]

#[cfg(windows)]
pub mod app;
pub mod board;
mod catch;
#[cfg(windows)]
#[allow(unsafe_code)]
mod clip;
#[cfg(windows)]
mod desk;
mod export;
mod file;
mod film;
mod hand;
mod icons;
mod ink;
#[path = "../../../shared/mail.rs"]
mod mail;
mod marks;
mod pdf;
#[cfg(windows)]
#[allow(unsafe_code)]
mod pen;
#[cfg(windows)]
#[allow(unsafe_code)]
mod print;
mod prompt;
mod sheet;
mod store;
#[allow(dead_code)]
mod theme;
