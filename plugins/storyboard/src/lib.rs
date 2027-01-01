//! 分镜速写板: storyboards drawn with a pen, shot by shot, on pages that are copied as pictures.
#![deny(unsafe_code)]

#[cfg(windows)]
pub mod app;
#[cfg(windows)]
#[allow(unsafe_code)]
mod audio;
pub mod board;
mod catch;
#[cfg(windows)]
#[allow(unsafe_code)]
mod clip;
mod cues;
#[cfg(windows)]
mod desk;
#[cfg(windows)]
mod example;
mod export;
mod file;
mod film;
mod hand;
mod icons;
mod ink;
#[path = "../../../shared/mail.rs"]
mod mail;
mod marks;
mod mix;
mod noise;
mod pdf;
#[cfg(windows)]
#[allow(unsafe_code)]
mod pen;
#[cfg(windows)]
#[allow(unsafe_code)]
mod print;
mod prompt;
mod sheet;
mod sound;
mod store;
#[cfg(windows)]
#[allow(unsafe_code)]
mod tablet;
#[allow(dead_code)]
mod theme;
