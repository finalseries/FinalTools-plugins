//! The process that reads, for the tests. What a file is called may say how it goes wrong once its text was handed over.
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    #[cfg(windows)]
    safe_read::worker::run(&[&bad::Bad, &preview_markdown::Markdown, &preview_text::Text]);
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
