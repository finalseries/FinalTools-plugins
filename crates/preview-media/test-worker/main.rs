//! The process of the tests that reads.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    let pictures = &preview_image::Pictures;
    let mut arguments = std::env::args().skip(1);
    let rigged = match arguments.next().as_deref() {
        Some("--without") => preview_media::Rigged {
            without_player: true,
            ..Default::default()
        },
        Some("--rigged") => preview_media::Rigged {
            folder: arguments.next().map(Into::into),
            ..Default::default()
        },
        _ => safe_read::worker::run(&[pictures, &preview_media::Films]),
    };
    safe_read::worker::run(&[pictures, &rigged])
}
