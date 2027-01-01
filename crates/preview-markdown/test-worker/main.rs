//! The process that reads, for the tests. What a file is called may say how it goes wrong once its text was handed over.
//! And the one that opens a link: it only writes down what it was to open.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let to = arguments.first().and_then(|a| a.strip_prefix("--open="));
    if let Some(to) = to {
        std::process::exit(opens(to, &arguments[1..]));
    }
    safe_read::worker::run(&[&bad::Bad, &preview_markdown::Markdown, &preview_text::Text]);
}

#[cfg(not(windows))]
fn main() {}

/// A line with what it was told, at once. Of `nobody` it says that there is no program for it, and of a `slow` one much later.
#[cfg(windows)]
fn opens(to: &str, how: &[String]) -> i32 {
    use std::io::{Read, Write};
    let mut name = Vec::new();
    std::io::stdin().read_to_end(&mut name).unwrap();
    let units = name.as_chunks::<2>().0.iter();
    let units: Vec<u16> = units.map(|unit| u16::from_le_bytes(*unit)).collect();
    let name = String::from_utf16(&units).unwrap();
    let line = format!("{} {name}\n", how.join(" "));
    let mut all = std::fs::OpenOptions::new();
    let mut file = all.create(true).append(true).open(to).unwrap();
    file.write_all(line.as_bytes()).unwrap();
    if name.contains("slow.") {
        std::thread::sleep(std::time::Duration::from_secs(5));
        file.write_all(b"failed\n").unwrap();
    }
    i32::from(name.contains("nobody"))
}

#[cfg(windows)]
mod bad {
    use safe_read::worker::{Decoder, Extent, Input, Out, Problem};
    use safe_read::Unit;

    /// Does what `Markdown` does up to where it is asked for something.
    pub struct Bad;

    impl Decoder for Bad {
        fn extensions(&self) -> &'static [&'static str] {
            &["md"]
        }

        fn unit(&self) -> Unit {
            Unit::Bytes
        }

        fn show(&self, input: &mut Input, out: &mut Out) -> Result<Extent, Problem> {
            let how = match input.name() {
                "hangs.md" => || loop {
                    std::hint::spin_loop();
                },
                "breaks.md" => || std::process::exit(3),
                "swells.md" => || {
                    let mut all = Vec::new();
                    loop {
                        all.push(vec![1_u8; 4 << 20]);
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                },
                _ => return Err(Problem::Unsupported),
            };
            preview_text::Text.show(input, out)?;
            out.opens(input)?;
            while out.next(input, true).is_none() {}
            how()
        }
    }
}
