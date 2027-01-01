//! The other processes of the tests: the one that reads a picture, and the one that copies it.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("--read") => safe_read::worker::run(&[&preview_image::Pictures, &Covers]),
        Some("--copy") => {
            aside::go();
            preview_image::copy::run()
        }
        _ => {}
    }
}

/// Of a file that is one from its sixth byte on.
#[cfg(windows)]
struct Covers;

#[cfg(windows)]
impl safe_read::worker::Decoder for Covers {
    fn extensions(&self) -> &'static [&'static str] {
        &["cover"]
    }

    fn show(
        &self,
        input: &mut safe_read::worker::Input,
        out: &mut safe_read::worker::Out,
    ) -> Result<safe_read::worker::Extent, safe_read::worker::Problem> {
        let mut bytes = vec![0; input.size() as usize];
        input.read_at(0, &mut bytes)?;
        let part = preview_image::cover::cover(input, out, bytes.split_off(5), 64);
        assert!(!out.has_begun() && input.head().starts_with(b"cover"));
        let part = part.ok_or(safe_read::worker::Problem::Damaged)?;
        out.part(&part, 1, Some(1));
        Ok(safe_read::worker::Extent::Whole)
    }
}

/// The clipboard that people use is not for tests. What starts a process does not decide which one that has, so it goes to
/// the test's by itself, or does nothing.
#[cfg(windows)]
mod aside {
    use windows::core::{w, HSTRING};
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::StationsAndDesktops::*;

    const ALL: u32 = 0x1000_0000;

    pub fn go() {
        let there = std::env::var("PREVIEW_TEST_STATION").is_ok_and(|name| is_there(&name));
        if !there {
            std::process::exit(99);
        }
    }

    fn is_there(name: &str) -> bool {
        // SAFETY: both are there as long as the process, and no more is written than there is room for.
        unsafe {
            let there = || -> windows::core::Result<String> {
                let station = OpenWindowStationW(&HSTRING::from(name), false, ALL)?;
                SetProcessWindowStation(station)?;
                let how = DESKTOP_CONTROL_FLAGS(0);
                SetThreadDesktop(OpenDesktopW(w!("Default"), how, false, ALL)?)?;
                let mut is = [0_u16; 128];
                let to = Some(is.as_mut_ptr().cast());
                let station = HANDLE(GetProcessWindowStation()?.0);
                GetUserObjectInformationW(station, UOI_NAME, to, 256, None)?;
                let end = is.iter().position(|c| *c == 0).unwrap_or(is.len());
                Ok(String::from_utf16_lossy(&is[..end]))
            };
            there().is_ok_and(|is| is == name && !is.eq_ignore_ascii_case("WinSta0"))
        }
    }
}
