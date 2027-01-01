//! The speaker with a server and an output that are made up: nothing is heard.

use std::net::{Ipv4Addr, TcpListener};
use std::sync::Mutex;

use super::desk::Fill;
use super::*;
use crate::lock;

const SOON: Duration = Duration::from_secs(10);
/// Frames an output has in hand at most.
const HAND: usize = 441;

/// What was heard, by rate.
type Tape = Arc<Mutex<Vec<(u32, f32)>>>;

/// An output much faster than a real one, so that a song is over soon.
fn output(tape: Tape) -> impl FnOnce(&Shared) {
    move |desk| {
        while let Some(rate) = desk.wanted() {
            let mut hand: Vec<[f32; 2]> = Vec::new();
            loop {
                let mut to = vec![[0.0; 2]; HAND - hand.len()];
                let (fill, count) = desk.fill(rate, hand.len() as u32, &mut to);
                hand.extend(&to[..count]);
                match fill {
                    Fill::Music | Fill::Nothing => {}
                    Fill::Hold if desk.wanted_soon().is_some() => {}
                    Fill::Hold | Fill::Close => break,
                    Fill::Drop => {
                        hand.clear();
                        desk.dropped();
                    }
                }
                let heard = hand.drain(..hand.len().min(100));
                lock(&tape).extend(heard.map(|f| (rate, f[0])));
                std::thread::sleep(Duration::from_micros(100));
            }
        }
    }
}

struct Server {
    listener: TcpListener,
    songs: TcpListener,
    line: TcpStream,
    heard: BufReader<TcpStream>,
    here: Here,
    standing: Receiver<Standing>,
    tape: Tape,
}

fn listen() -> TcpListener {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap()
}

fn accept(listener: &TcpListener) -> (TcpStream, BufReader<TcpStream>) {
    let line = listener.accept().unwrap().0;
    line.set_read_timeout(Some(SOON)).unwrap();
    let from = BufReader::new(line.try_clone().unwrap());
    (line, from)
}

/// The word of the next message, and the milliseconds that were heard.
fn told(from: &mut impl Read) -> Option<(String, u32)> {
    let mut head = [0; 8];
    from.read_exact(&mut head).ok()?;
    let length = u32::from_be_bytes(head[4..].try_into().unwrap());
    let mut rest = vec![0; length as usize];
    from.read_exact(&mut rest).unwrap();
    Some(match &head[..4] {
        b"STAT" => (
            String::from_utf8(rest[..4].into()).unwrap(),
            u32::from_be_bytes(rest[43..47].try_into().unwrap()),
        ),
        word => (String::from_utf8(word.into()).unwrap(), 0),
    })
}

impl Server {
    fn new() -> Server {
        let (listener, tape) = (listen(), Tape::default());
        let (says, standing) = channel();
        let here = start_at(
            listener.local_addr().unwrap(),
            [2, 0, 0, 0, 0, 1],
            "书房".into(),
            output(tape.clone()),
            move |s| says.send(s).unwrap_or(()),
        );
        let (line, mut heard) = accept(&listener);
        assert_eq!(told(&mut heard).unwrap().0, "HELO");
        Server {
            listener,
            songs: listen(),
            line,
            heard,
            here,
            standing,
            tape,
        }
    }

    fn say(&mut self, word: &[u8; 4], rest: &[u8]) {
        let mut packet = (rest.len() as u16 + 4).to_be_bytes().to_vec();
        packet.extend(word);
        packet.extend(rest);
        self.line.write_all(&packet).unwrap();
    }

    fn strm(&mut self, start: &[u8], number: u32, rest: &[u8]) {
        let mut packet = start.to_vec();
        packet.resize(14, 0);
        packet.extend(number.to_be_bytes());
        packet.extend(rest);
        self.say(b"strm", &packet);
    }

    /// Has it play a song of 16 bits, and sends that, when it is asked for in the right way.
    fn song(&mut self, start: &[u8], frames: usize, sample: i16) {
        let port = self.songs.local_addr().unwrap().port().to_be_bytes();
        let mut rest = [&port[..], &[0; 4]].concat();
        rest.extend(b"GET /song HTTP/1.0\r\n\r\n");
        self.strm(start, 0, &rest);
        let song = [sample.to_le_bytes(); 2].concat().repeat(frames);
        self.answer("Server: Roon", song);
    }

    /// Answers who asks for a song; the connection stays open for as long as what comes back.
    fn answer(&self, head: &str, song: Vec<u8>) -> TcpStream {
        let (mut line, mut asked) = accept(&self.songs);
        let mut question = [0; 22];
        asked.read_exact(&mut question).unwrap();
        assert_eq!(&question, b"GET /song HTTP/1.0\r\n\r\n");
        let (open, head) = (
            line.try_clone().unwrap(),
            format!("HTTP/1.0 200 OK\r\n{head}\r\n\r\n"),
        );
        std::thread::spawn(move || {
            let _ = line.write_all(head.as_bytes());
            let _ = line.write_all(&song);
        });
        open
    }

    /// Waits for this word; and how much was heard then.
    fn until(&mut self, word: &str) -> u32 {
        loop {
            let (told, heard) = told(&mut self.heard).expect("it is there");
            if told == word {
                return heard;
            }
        }
    }

    /// How much was heard with this rate and about as loud as this.
    fn count(&self, rate: u32, loud: f32) -> usize {
        let tape = lock(&self.tape);
        let is = |f: &&(u32, f32)| f.0 == rate && (f.1 - loud).abs() < 1e-3;
        tape.iter().filter(is).count()
    }
}

const HALF: i16 = 16384;
const CD: &[u8] = b"s1p1321\x01";

#[test]
fn songs_follow_each_other_without_a_gap() {
    let mut server = Server::new();
    server.say(b"setd", b"\0");
    server.until("SETD");
    server.strm(b"t", 7, &[]);
    server.until("STMt");
    assert_eq!(server.standing.recv_timeout(SOON), Ok(Standing::Known));
    server.song(CD, 44100, HALF);
    assert_eq!(server.standing.recv_timeout(SOON), Ok(Standing::On));
    for word in ["STMf", "STMc", "STMe", "RESP", "STMd"] {
        server.until(word);
    }
    // The next one has another rate, and the one before is heard to its end.
    server.song(b"s1p1421\x01", 4800, HALF / 2);
    assert_eq!(server.until("STMu"), 100);
    // It gets as loud as it is to be, without a click.
    let first = server.count(44100, 0.5);
    assert!(first > 44100 - HAND * 2, "{first}");
    assert_eq!(server.count(48000, 0.25), 4800);
    assert_eq!(lock(&server.tape).len(), 48900);
}

#[test]
fn it_waits_for_the_word_and_pauses_and_stops() {
    let mut server = Server::new();
    server.song(b"s0p1321\x01", 44100 * 60, HALF);
    server.until("STMl");
    assert!(lock(&server.tape).is_empty(), "nobody said so yet");
    server.strm(b"u", 0, &[]);
    server.until("STMs");
    server.strm(b"p", 0, &[]);
    server.until("STMp");
    let count = |s: &Server| lock(&s.tape).len();
    std::thread::sleep(Duration::from_millis(50));
    let paused = count(&server);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(count(&server), paused);
    let mut quiet = vec![0; 8];
    quiet.extend([1, 255, 0, 0, 0x40, 0, 0, 0, 0x40, 0]);
    server.say(b"audg", &quiet);
    server.strm(b"u", 0, &[]);
    server.until("STMr");
    std::thread::sleep(Duration::from_millis(100));
    assert!(server.count(44100, 0.125) > 0, "a quarter as loud");
    server.strm(b"q", 0, &[]);
    server.until("STMf");
    std::thread::sleep(Duration::from_millis(50));
    let stopped = count(&server);
    assert!(stopped < 44100 * 60);
    server.strm(b"t", 1, &[]);
    assert_eq!(server.until("STMt"), 0);
    // Not what was left of the one before.
    server.song(CD, 100, HALF);
    server.until("STMu");
    assert_eq!(count(&server), stopped + 100);
}

#[test]
fn a_song_that_is_none_is_said_so() {
    let mut server = Server::new();
    server.song(b"s1f\0\0\0\0\x01", 100, HALF);
    server.until("STMn");
    // One that says how it sounds, and then nothing that can be read.
    let port = server.songs.local_addr().unwrap().port().to_be_bytes();
    let mut file = b"fLaC\x80\0\0\x22\x10\0\x10\0\0\0\0\0\0\0\x0a\xc4\x42\xf0".to_vec();
    file.resize(42 + 500, 0);
    server.strm(
        b"s1f\0\0\0\0\x01",
        0,
        &[&port[..], &[0; 4], b"GET /song HTTP/1.0\r\n\r\n"].concat(),
    );
    server.answer("Server: Roon", file);
    server.until("STMn");
    server.song(CD, 100, HALF);
    server.until("STMu");
    assert_eq!(lock(&server.tape).len(), 100);
}

#[test]
fn a_song_is_as_long_as_its_server_says() {
    let mut server = Server::new();
    let port = server.songs.local_addr().unwrap().port().to_be_bytes();
    let ask = |host: [u8; 4]| [&port[..], &host, b"GET /song HTTP/1.0\r\n\r\n"].concat();
    let song = vec![0; 100 * 4 + 40];
    server.strm(CD, 0, &ask([127, 0, 0, 1]));
    let _open = server.answer("Content-Length: 400", song.clone());
    server.until("STMd");
    server.until("STMu");
    assert_eq!(lock(&server.tape).len(), 100);
    server.strm(CD, 0, &ask([0; 4]));
    let _open = server.answer("Transfer-Encoding: chunked", song);
    server.until("STMn");
    // Nobody else is asked, whatever the server says.
    server.strm(CD, 0, &ask([127, 0, 0, 2]));
    server.until("STMn");
    server.songs.set_nonblocking(true).unwrap();
    assert!(server.songs.accept().is_err());
}

#[test]
fn it_comes_back_to_the_server_and_leaves_when_it_is_over() {
    let mut server = Server::new();
    server.line.shutdown(std::net::Shutdown::Both).unwrap();
    assert_eq!(server.standing.recv_timeout(SOON), Ok(Standing::Silent));
    (server.line, server.heard) = accept(&server.listener);
    assert_eq!(server.until("HELO"), 0);
    server.song(CD, 100, HALF);
    server.until("STMu");
    drop(server.here);
    while told(&mut server.heard).is_some() {}
}
