//! The process that reads, for the tests: its decoders show the bytes of a file as they are, and break in every way a
//! decoder may, by the file's extension.

// As a plug-in's program: no console, and no process to go with one.
#![windows_subsystem = "windows"]

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    let mut arguments = std::env::args_os().skip(1);
    match arguments
        .next()
        .as_deref()
        .and_then(std::ffi::OsStr::to_str)
    {
        // Never reads what it is told.
        Some("deaf") => loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
        },
        // Ends at once, and leaves a byte in this file to be counted by.
        Some("frail") => {
            let log = std::fs::File::options()
                .create(true)
                .append(true)
                .open(arguments.next().unwrap());
            std::io::Write::write_all(&mut log.unwrap(), b"1").unwrap();
            return;
        }
        _ => {}
    }
    safe_read::worker::run(&[
        &bytes::Bytes,
        &text::Text,
        &naughty::Naughty,
        &film::Moving,
        &play::Either,
        &play::Player,
        &book::Asked,
        &beside::Naming,
    ])
}

#[cfg(windows)]
mod bytes {
    use safe_read::kind::Format;
    use safe_read::worker::{Decoder, Extent, Input, Out, Problem};

    /// Shows this much of a file and no more.
    pub const LIMIT: u64 = 32 << 20;
    /// Takes on a PDF up to this size, and shows it whole or not at all.
    const WHOLE_LIMIT: u64 = 1 << 20;

    pub struct Bytes;

    impl Decoder for Bytes {
        /// All but ZIP, which stands for a format of a later day.
        fn formats(&self) -> &'static [Format] {
            use Format::*;
            &[Png, Jpeg, Gif, WebP, Pdf, Bmp, Tiff, Heic, Avif]
        }

        fn has_support(&self, format: Format) -> bool {
            format != Format::Avif
        }

        fn show(&self, input: &mut Input, out: &mut Out) -> Result<Extent, Problem> {
            // What its extension promised is not there, or what comes after the beginning is not as it should be.
            let format = safe_read::kind::by_head(input.head(), None).ok_or(Problem::Damaged)?;
            if input
                .head()
                .windows(9)
                .any(|w| w == b"(damaged)" || w == b"plaintext")
            {
                return Err(Problem::Damaged);
            }
            if format == Format::Pdf && input.size() > WHOLE_LIMIT {
                return Err(Problem::TooLarge(WHOLE_LIMIT));
            }
            all(input, out)
        }
    }

    pub fn all(input: &mut Input, out: &mut Out) -> Result<Extent, Problem> {
        let size = input.size();
        let (mut at, mut part) = (0, vec![0; 1 << 20]);
        while at < size.min(LIMIT) {
            let n = input.read_at(at, &mut part)?;
            if n == 0 {
                break;
            }
            at += n as u64;
            out.part(&part[..n], at, Some(size));
        }
        Ok(if size > LIMIT {
            Extent::Part
        } else {
            Extent::Whole
        })
    }
}

#[cfg(windows)]
mod text {
    use safe_read::worker::{Decoder, Extent, Input, Out, Problem};

    pub struct Text;

    impl Decoder for Text {
        fn extensions(&self) -> &'static [&'static str] {
            &["txt", "log"]
        }

        fn is_text(&self, head: &[u8], _: Option<&str>) -> bool {
            !head.contains(&0) && std::str::from_utf8(head).is_ok()
        }

        fn show(&self, input: &mut Input, out: &mut Out) -> Result<Extent, Problem> {
            super::bytes::all(input, out)
        }
    }
}

/// Pictures of eight bytes: how many were made before this one, and one of the file's own bytes a little further on each
/// time. After the word `film` the file says what goes wrong, and with which one.
#[cfg(windows)]
mod film {
    use safe_read::worker::{Decoder, Extent, Input, Out, Problem, Shown};

    pub struct Moving;

    impl Decoder for Moving {
        fn extensions(&self) -> &'static [&'static str] {
            &["film"]
        }

        fn show(&self, input: &mut Input, out: &mut Out) -> Result<Extent, Problem> {
            let head = String::from_utf8_lossy(input.head()).into_owned();
            let mut words = head.split_whitespace().skip(1);
            let how = words.next().unwrap_or_default().to_owned();
            let at: u64 = words.next().and_then(|n| n.parse().ok()).unwrap_or(0);
            out.part(&0_u64.to_le_bytes(), 1, Some(1));
            // Until it was written anew.
            let mut byte = [0];
            while how == "slow" && byte != [9] {
                std::thread::sleep(std::time::Duration::from_millis(5));
                input.read_at(8 << 20, &mut byte)?;
            }
            input.keep(64 << 20)?;
            out.moves(input, 20_000)?;
            let asks = out.asks();
            for n in 1.. {
                asks.take(|| input.rest());
                match how.as_str() {
                    "hang" if n == at => loop {
                        std::hint::spin_loop();
                    },
                    "exit" if n == at => std::process::exit(3),
                    "damaged" if n == at => return Err(Problem::Damaged),
                    _ => {}
                }
                let mut byte = [0];
                input.read_at((n << 20) % input.size().max(1), &mut byte)?;
                let part = n | u64::from(byte[0]) << 32;
                out.part(&part.to_le_bytes(), 1, Some(1));
                out.frame(Shown {
                    time: 20_000,
                    ..Shown::default()
                });
            }
            Ok(Extent::Whole)
        }
    }
}

/// Plays nothing, and does as it is told: a seek goes to the byte of the file it reads there. After the word `play` the file
/// says what goes wrong with it.
#[cfg(windows)]
mod play {
    use std::sync::mpsc::channel;

    use safe_read::play::{Command, Going, Media, Now};
    use safe_read::worker::{Decoder, Extent, Input, Out, Problem};
    use safe_read::Unplayable;

    /// Of the same extension, for those that are none of the other's.
    pub struct Either;

    impl Decoder for Either {
        fn extensions(&self) -> &'static [&'static str] {
            &["both"]
        }

        fn show(&self, input: &mut Input, out: &mut Out) -> Result<Extent, Problem> {
            if !input.head().starts_with(b"text") {
                return Err(Problem::Unsupported);
            }
            super::bytes::all(input, out)
        }
    }

    pub struct Player;

    impl Decoder for Player {
        fn extensions(&self) -> &'static [&'static str] {
            &["both", "play"]
        }

        fn show(&self, input: &mut Input, out: &mut Out) -> Result<Extent, Problem> {
            let head = input.head().to_vec();
            let text = String::from_utf8_lossy(&head);
            let how = text.split_whitespace().nth(1).unwrap_or_default();
            if how == "not" {
                return Err(Problem::Unplayable(Unplayable::Unknown));
            }
            // What is shown to itself is seen by nobody else.
            let ((), caught) = out.catch(|out| {
                input.instead(b"cover".to_vec(), |input| {
                    out.part(input.head(), input.size(), None);
                });
            });
            assert!(!out.has_begun() && input.head() == head);
            let (tell, told) = channel();
            let media = Media {
                length: Some(input.size()),
                title: Some("a\u{202E}b".into()),
                ..Media::default()
            };
            // The number of something it has no such thing of.
            let picture = (how == "wrong").then_some(0xFFFF_FFF0);
            out.plays(input, media, picture, &caught.concat(), move |command| {
                let _ = tell.send(command);
            })?;
            let mut now = Now::default();
            for command in told {
                match (how, command) {
                    ("hang", _) => continue,
                    ("exit", _) => std::process::exit(3),
                    (_, Command::Play) => now.going = Going::Plays,
                    (_, Command::Pause) => now.going = Going::Paused,
                    (_, Command::Seek(at)) => {
                        let mut byte = [0];
                        input.read_at(at, &mut byte)?;
                        now.at = u64::from(byte[0]);
                    }
                    (_, Command::Speed(speed)) => now.speed = speed,
                    _ => {}
                }
                out.now(now, 1);
            }
            Ok(Extent::Whole)
        }
    }
}

/// A file that is read as it is looked at. What is asked for is a word that says what it does, and what it does it to; the
/// answer has the word, whether the key was given, and the byte of the file at that many times 64 KB.
#[cfg(windows)]
mod book {
    use safe_read::worker::{Decoder, Extent, Input, Out, Problem};

    pub struct Asked;

    impl Decoder for Asked {
        fn extensions(&self) -> &'static [&'static str] {
            &["book"]
        }

        fn show(&self, input: &mut Input, out: &mut Out) -> Result<Extent, Problem> {
            let head = String::from_utf8_lossy(input.head()).into_owned();
            input.remember(256 << 10);
            if !head.starts_with("bare") {
                out.part(b"cover", 1, Some(1));
            }
            out.opens(input)?;
            if head.starts_with("lost") {
                std::process::exit(3);
            }
            out.part(b"more", 1, Some(1));
            out.answer(false);
            let mut key = String::new();
            loop {
                let Some(ask) = out.next(input, true) else {
                    continue;
                };
                let ask = String::from_utf8_lossy(ask.bytes()).into_owned();
                let (word, what) = ask.split_once(' ').unwrap_or((&ask, ""));
                let n: u64 = what.parse().unwrap_or(0);
                match word {
                    "key" => what.clone_into(&mut key),
                    "slow" => std::thread::sleep(std::time::Duration::from_millis(n)),
                    "hang" => loop {
                        std::hint::spin_loop();
                    },
                    "exit" => std::process::exit(3),
                    "damaged" => return Err(Problem::Damaged),
                    "grow" => {
                        let mut all = Vec::new();
                        loop {
                            all.push(vec![1_u8; 1 << 20]);
                            std::thread::sleep(std::time::Duration::from_millis(2));
                        }
                    }
                    _ => {}
                }
                let mut byte = [0];
                input.read_at(n << 16, &mut byte)?;
                out.part(format!("{ask} [{key}] {}", byte[0]).as_bytes(), 1, Some(1));
                out.answer(word == "key");
            }
        }
    }
}

/// Each line has the names of a file beside this one, with `/` between them. Shown is what is in that, or why it is not.
#[cfg(windows)]
mod beside {
    use safe_read::worker::{Decoder, Extent, Input, Out, Problem};

    pub struct Naming;

    impl Decoder for Naming {
        fn extensions(&self) -> &'static [&'static str] {
            &["names"]
        }

        fn show(&self, input: &mut Input, out: &mut Out) -> Result<Extent, Problem> {
            let lines = String::from_utf8_lossy(input.head()).into_owned();
            for line in lines.lines() {
                let names: Vec<&str> = line.split('/').collect();
                let shown = input.beside(&names, |file| {
                    let mut all = vec![0; file.size() as usize];
                    let read = file.read_at(0, &mut all)?;
                    all.truncate(read);
                    // Nothing further is to be had from there.
                    let more = file.beside(&["in.png"], |_| ());
                    assert_eq!(more, Err(safe_read::beside::Refused::NotAllowed));
                    let is_begun = all.starts_with(file.head());
                    Ok::<_, Problem>((file.extension().map(str::to_owned), is_begun, all))
                });
                let shown = match shown {
                    Ok(Ok((extension, true, all))) => {
                        let sum: u64 = all.iter().map(|b| u64::from(*b)).sum();
                        format!("{} {} {sum}", extension.unwrap_or_default(), all.len())
                    }
                    other => format!("{other:?}"),
                };
                out.part(format!("{line}: {shown}\n").as_bytes(), 1, None);
            }
            Ok(Extent::Whole)
        }
    }
}

#[cfg(windows)]
mod naughty {
    use safe_read::worker::{Decoder, Extent, Input, Out, Problem};

    pub struct Naughty;

    impl Decoder for Naughty {
        fn extensions(&self) -> &'static [&'static str] {
            &[
                "abort", "panic", "wild", "deep", "exit", "hang", "tease", "leave", "huge", "grow",
                "reserve", "start", "babble",
            ]
        }

        fn show(&self, input: &mut Input, out: &mut Out) -> Result<Extent, Problem> {
            let head = String::from_utf8_lossy(input.head()).into_owned();
            // More may follow the word, to be found again where it should not be.
            match head.split_whitespace().next().unwrap_or_default() {
                "abort" => std::process::abort(),
                "panic" => panic!("with something private in it: {head}"),
                "wild" => {
                    // SAFETY: none. This is how a decoder breaks.
                    unsafe { std::ptr::null_mut::<u8>().write_volatile(1) }
                }
                "deep" => {
                    println!("{}", deep(1));
                }
                "exit" => std::process::exit(0),
                "hang" => spin(),
                "tease" => {
                    out.part(b"some", 4, None);
                    spin()
                }
                "leave" => {
                    out.part(b"some", 4, Some(9));
                    std::process::abort()
                }
                "huge" => {
                    let size = usize::try_from(1_u64 << 36).unwrap_or(usize::MAX / 4);
                    let size = std::hint::black_box(size);
                    out.part(&vec![1; size][..1], 1, None);
                }
                "grow" => {
                    let mut all = Vec::new();
                    loop {
                        all.push(vec![1_u8; 1 << 20]);
                        std::thread::sleep(std::time::Duration::from_millis(2));
                    }
                }
                // Reserved and never used, as a decoder's tables are: 1 GB of it is nothing to stop anybody for.
                "reserve" => {
                    let much: Vec<u8> = Vec::with_capacity(1 << 30);
                    std::thread::sleep(std::time::Duration::from_millis(500));
                    out.part(
                        format!("{} KB", much.capacity() >> 10).as_bytes(),
                        1,
                        Some(1),
                    );
                }
                "start" => {
                    let started = std::process::Command::new("cmd.exe").arg("/c").status();
                    out.part(if started.is_ok() { b"yes" } else { b"no" }, 1, Some(1));
                }
                // Among the frames, where `println!` would go in a decoder that forgets where it is.
                "babble" => println!("{}", "hello ".repeat(100)),
                _ => return Err(Problem::Damaged),
            }
            Ok(Extent::Whole)
        }
    }

    fn spin() -> ! {
        loop {
            std::hint::black_box(());
        }
    }

    #[allow(unconditional_recursion)]
    fn deep(n: u64) -> u64 {
        let more = std::hint::black_box([n; 64]);
        deep(more[3] + 1) + more[5]
    }
}
