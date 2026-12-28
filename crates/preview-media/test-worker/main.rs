//! The process of the tests that reads.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    let pictures = &preview_image::Pictures;
    match std::env::args().nth(1).as_deref() {
        Some("--without") => safe_read::worker::run(&[pictures, &preview_media::WithoutPlayer]),
        _ => safe_read::worker::run(&[pictures, &preview_media::Films]),
    }
}
