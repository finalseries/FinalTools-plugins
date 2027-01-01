//! 图片与视频编辑: cuts, marks and covers a picture, and leaves the original as it is.
#![cfg(windows)]
#![deny(unsafe_code)]

pub mod app;
#[allow(unsafe_code)]
mod clip;
mod cut;
mod desk;
mod icons;
#[allow(unsafe_code)]
mod letters;
mod look;
#[path = "../../../shared/mail.rs"]
mod mail;
mod paint;
#[allow(dead_code)]
mod theme;
