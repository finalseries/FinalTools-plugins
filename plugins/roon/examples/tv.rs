//! A song from YouTube on the TV at an address, without the plug-in around it: `cargo run -p roon --example tv --
//! <address:8009> <id of the song> [seconds [title artist]]`. With its title and artist there are its words too. It is heard there, rests, goes on, is put to another place, and goes on here
//! without a sound. An address of this computer is a TV that is made up, and not encrypted.
//!
//! With `KEYS=1` it is the remote's: it only plays there for these seconds, twice in a row so that there is a next one, and tells
//! each key the page says was `pressed`, and each `key` it makes of them.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use roon::browse::Act;
use roon::cast::{self, find::Tv, Dial, How};
use roon::kept::{Kept, Source};
use roon::keys::{Keys, Press};
use roon::link::{Desk, Input, News, Order, Way};
use roon::lyrics;
use roon::player::Player;
use roon::sood::Server;
use roon::tube::{deck::Track, Heard, Tools, OUTPUT};
use serde_json::{Deserializer, Value};

struct Out(Arc<Mutex<Player>>);

fn lock(player: &Mutex<Player>) -> MutexGuard<'_, Player> {
    player.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Way for Out {
    fn tell(&mut self, news: News) {
        if let News::Said { text, .. } = &news {
            eprintln!("said: {text}");
        }
        lock(&self.0).news(news);
    }

    fn save(&mut self, _: &Kept) -> bool {
        true
    }

    fn keys(&mut self, _: &Keys) -> Vec<Press> {
        vec![]
    }

    fn find(&mut self, _: Option<&str>) -> Vec<Server> {
        vec![]
    }
}

/// A connection to the TV, of which it is told which keys came.
struct Tap<L> {
    line: L,
    came: Vec<u8>,
    began: Instant,
}

impl<L: Read> Read for Tap<L> {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        let length = self.line.read(to)?;
        self.came.extend(&to[..length]);
        // Each message has its length before it, and one text in it.
        while let Some((long, rest)) = self.came.split_first_chunk::<4>() {
            let long = u32::from_be_bytes(*long) as usize;
            let Some(body) = rest.get(..long) else {
                break;
            };
            let text = body.windows(2).position(|w| w == b"{\"");
            let what = text.and_then(|at| {
                let mut all = Deserializer::from_slice(&body[at..]).into_iter::<Value>();
                all.next()?.ok()
            });
            if let Some(what) = what.filter(|w| w["t"] == "pressed" || w["t"] == "key") {
                let at = self.began.elapsed().as_secs_f32();
                eprintln!("{at:7.2} s: the remote {what}");
            }
            self.came.drain(..4 + long);
        }
        Ok(length)
    }
}

impl<L: Write> Write for Tap<L> {
    fn write(&mut self, all: &[u8]) -> io::Result<usize> {
        self.line.write(all)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.line.flush()
    }
}

fn main() {
    let began = Instant::now();
    let keys = std::env::var("KEYS").is_ok_and(|k| k == "1");
    let mut args = std::env::args().skip(1);
    let at: SocketAddr = args
        .next()
        .and_then(|a| a.parse().ok())
        .expect("an address");
    let id = args.next().expect("the id of a song");
    let long = args.next().and_then(|a| a.parse().ok()).unwrap_or(12);
    let title = args.next().unwrap_or("试听".into());
    let artist = args.next().unwrap_or("FinalTools".into());
    let folder = std::env::temp_dir().join("roon-tv-example");
    std::fs::create_dir_all(&folder).expect("a folder");

    let (orders, inputs) = channel();
    let (ring, rings) = channel();
    let (ring_too, rings_too) = channel();
    let bell = move || {
        let _ = (ring.send(()), ring_too.send(()));
    };
    let mut player = Player::new(orders.clone(), Arc::new(bell));
    player.from(Source::YouTube);
    let far = player.far();
    let player = Arc::new(Mutex::new(player));
    let mut kept = Kept {
        source: Source::YouTube,
        ..Kept::default()
    };
    (kept.tube.muted, kept.tube.radio) = (true, false);
    let mut desk = Desk::new(Out(player.clone()), kept);
    desk.far = far;
    let site = lyrics::internet();
    lyrics::follow(player.clone(), site, folder.clone(), rings_too);
    let back = orders.clone();
    std::thread::spawn(move || {
        roon::source::work(desk, &folder, &back, inputs, || Tools::new(&folder))
    });
    let dial: Dial = match at.ip().is_loopback() {
        true => Arc::new(|at| {
            let socket = TcpStream::connect(at)?;
            socket.set_read_timeout(Some(Duration::from_millis(100)))?;
            Ok(Box::new(socket))
        }),
        false => cast::dial(),
    };
    let dial: Dial = match keys {
        true => Arc::new(move |at| {
            let (line, came) = (dial(at)?, Vec::new());
            Ok(Box::new(Tap { line, came, began }))
        }),
        false => dial,
    };
    let (alive, over) = channel();
    cast::follow(player.clone(), dial, cast::Times::default(), rings, alive);

    let look = |what: &str, long: u64| {
        eprintln!("-- {what}");
        for _ in 0..long {
            std::thread::sleep(Duration::from_secs(1));
            let player = lock(&player);
            let zone = player.live();
            let playing = zone.and_then(|z| z.playing.as_ref());
            eprintln!(
                "{:5.1} s: {:?} at {:?}, the TV {:?}, silent {:?}, volume {:?}, words {}",
                began.elapsed().as_secs_f32(),
                zone.map(|z| z.state),
                playing.and_then(|p| p.position),
                player.screens().how,
                player.silent(),
                zone.and_then(|z| z.outputs[0].volume.as_ref()?.value),
                player.words().is_some_and(|w| *w != lyrics::Words::None),
            );
        }
    };
    let control = |what| {
        let zone = OUTPUT.into();
        lock(&player).order(Order::Control { zone, what });
    };
    let track = Track {
        image: Some(format!("https://i.ytimg.com/vi/{id}")),
        id,
        title,
        artist,
        ..Track::default()
    };
    let song = Heard::Do(Act::Now, Arc::new(vec![track; if keys { 2 } else { 1 }]));
    let _ = orders.send(Input::Tube(song));
    look("here", 3);
    let tv = Tv {
        id: "example".into(),
        name: "TV".into(),
        at,
    };
    lock(&player).screen(|s| s.show(Some(tv)));
    let by = Instant::now() + Duration::from_secs(30);
    while lock(&player).screens().how == How::Opens && Instant::now() < by {
        std::thread::sleep(Duration::from_millis(100));
    }
    look("on the TV", long);
    if !keys {
        control("pause");
        look("it rests", 3);
        control("play");
        look("it goes on", 3);
        let (zone, to) = (OUTPUT.into(), 60);
        lock(&player).order(Order::Seek { zone, to });
        look("from 60 s", 6);
        lock(&player).screen(|s| s.show(None));
        look("here again", 4);
    }
    lock(&player).close();
    let _ = orders.send(Input::Order(Order::Stop));
    let _ = over.recv_timeout(Duration::from_secs(5));
}
