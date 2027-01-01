//! A server for the tests, on this computer: it answers `/__down` and `/__up` as the real ones do, or as it is told.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Duration;

/// What it does wrong. A request of no bytes, which asks whether it is there, it answers in any case but the first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wrong {
    #[default]
    Nothing,
    /// 429 to everything, for the next 3403 seconds.
    All,
    /// This status to a download.
    Down(u16),
    /// This status to an upload.
    Up(u16),
    /// 413 to an upload, so many milliseconds after all of it was read.
    Late(u64),
    /// 429 to a request of no bytes once a download has begun.
    Loaded,
    /// 429 to everything but the first request.
    Soon,
    /// Says that a download begins, and nothing after that.
    Silent,
}

#[derive(Clone, Default)]
pub struct Counted {
    /// Bytes of downloads it wrote, and of uploads it read.
    pub down: Arc<AtomicU64>,
    pub up: Arc<AtomicU64>,
    /// Requests.
    pub asked: Arc<AtomicU64>,
}

/// Megabits a second for each connection.
pub const PACE: u64 = 40;

/// Its port. It serves until the test's process ends.
pub fn serve(wrong: Wrong) -> (u16, Counted) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let (port, counted) = (listener.local_addr().unwrap().port(), Counted::default());
    let shared = counted.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let counted = shared.clone();
            // A client that leaves in the middle ends it.
            std::thread::spawn(move || answer(stream, wrong, &counted));
        }
    });
    (port, counted)
}

fn answer(stream: TcpStream, wrong: Wrong, counted: &Counted) -> std::io::Result<()> {
    stream.set_nodelay(true)?;
    let mut stream = BufReader::new(stream);
    loop {
        let (mut first, mut line) = (String::new(), String::new());
        if stream.read_line(&mut first)? == 0 {
            return Ok(());
        }
        while line != "\r\n" {
            line.clear();
            if stream.read_line(&mut line)? == 0 {
                return Ok(());
            }
        }
        let bytes = first.split_once("bytes=").and_then(|(_, rest)| {
            let digits = rest.split(' ').next()?;
            digits.parse::<u64>().ok()
        });
        let bytes = bytes.expect("each request says how many bytes");
        let upload = first.starts_with("POST /__up?");
        assert!(upload || first.starts_with("GET /__down?"), "{first}");
        let before = counted.asked.fetch_add(1, Relaxed);
        let status = match wrong {
            Wrong::All => 429,
            Wrong::Soon if before > 0 => 429,
            Wrong::Down(status) if !upload && bytes > 0 => status,
            Wrong::Up(status) if upload => status,
            Wrong::Late(_) if upload => 413,
            Wrong::Loaded if bytes == 0 && counted.down.load(Relaxed) > 0 => 429,
            _ => 200,
        };
        let late = match wrong {
            Wrong::Late(ms) if upload => Some(Duration::from_millis(ms)),
            _ => None,
        };
        let moves = status == 200 || late.is_some();
        let (mut chunk, mut left) = (vec![0; 16 * 1024], if moves { bytes } else { 0 });
        let pause = Duration::from_micros(chunk.len() as u64 * 8 / PACE);
        if upload {
            while left > 0 {
                let part = (left as usize).min(chunk.len());
                stream.read_exact(&mut chunk[..part])?;
                counted.up.fetch_add(part as u64, Relaxed);
                left -= part as u64;
                std::thread::sleep(pause);
            }
        }
        if let Some(late) = late {
            std::thread::sleep(late);
        }
        let close = if status == 200 {
            ""
        } else {
            "Connection: close\r\nRetry-After: 3403\r\n"
        };
        let head = format!(
            "HTTP/1.1 {status} X\r\nContent-Length: {left}\r\nCF-RAY: 0123456789abcdef-TST\r\nServer-Timing: cfSpeedEdge;dur=0\r\n{close}\r\n"
        );
        stream.get_mut().write_all(head.as_bytes())?;
        if status != 200 {
            // What still comes is taken first: a connection that is closed over it loses the answer on its way.
            stream.get_mut().shutdown(Shutdown::Write)?;
            stream
                .get_mut()
                .set_read_timeout(Some(Duration::from_secs(5)))?;
            std::io::copy(&mut stream, &mut std::io::sink())?;
            return Ok(());
        }
        if wrong == Wrong::Silent && left > 0 {
            std::thread::sleep(Duration::from_secs(30));
        }
        while left > 0 {
            let part = (left as usize).min(chunk.len());
            stream.get_mut().write_all(&chunk[..part])?;
            counted.down.fetch_add(part as u64, Relaxed);
            left -= part as u64;
            std::thread::sleep(pause);
        }
    }
}
