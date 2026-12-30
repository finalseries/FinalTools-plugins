//! What is on the desk goes to a TV instead of an output of this computer.

use super::desk::{Fill, Shared};
use crate::air::{Far, AHEAD, PIECE, TURN};

/// Plays as long as the rate stays the same and the TV is there. What that did not say it heard is heard once more by the next.
pub fn song(desk: &Shared, far: &Far, rate: u32) {
    let Some(mut id) = far.begin(None) else {
        return;
    };
    desk.is_far(true);
    let most = u64::from(rate) * AHEAD.as_millis() as u64 / 1000;
    let mut to = vec![[0.0; 2]; PIECE];
    let (mut given, mut heard, mut ended) = (0, 0, false);
    loop {
        let Some(now) = far.heard(id) else {
            return desk.holds((given - heard) as u32);
        };
        heard = now.frames.min(given);
        far.loud(id, desk.is_loud());
        let waiting = (given - heard) as u32;
        let room = match given - heard + PIECE as u64 > most {
            true => 0,
            false => PIECE,
        };
        // Where it is to be silent nothing is written, and what was here before would be heard again.
        to[..room].fill([0.0; 2]);
        let (fill, count) = desk.fill(rate, waiting, &mut to[..room]);
        if count > 0 {
            far.give(id, rate, &to[..count]);
            given += count as u64;
            ended = false;
        }
        match fill {
            Fill::Music => {
                far.hold(id, false);
                if count == PIECE {
                    continue;
                }
            }
            Fill::Nothing => {}
            Fill::Hold => {
                far.hold(id, true);
                if desk.wanted_soon().is_none() && waiting == 0 {
                    return;
                }
                continue;
            }
            Fill::Drop => {
                let Some(next) = far.begin(None) else { return };
                (id, given, heard, ended) = (next, 0, 0, false);
                desk.dropped();
                continue;
            }
            Fill::Close => return,
        }
        if !ended && given > heard && desk.is_given() {
            far.end(id);
            ended = true;
        }
        far.rest(TURN);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{channel, Receiver};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::super::decode::Hears;
    use super::super::desk::Puts;
    use super::super::wire::{Form, Stream};
    use super::super::Heard;
    use super::*;

    const RATE: u32 = 48000;

    /// A TV that hears what it is given when it is told to.
    struct Tv {
        far: Arc<Far>,
        desk: Arc<Shared>,
        said: Receiver<Heard>,
        id: u64,
        given: u64,
        held: bool,
        ends: u32,
        loud: f64,
        /// The first number of each piece, which are the frames of the song counted.
        firsts: Vec<i32>,
    }

    impl Tv {
        fn new() -> Tv {
            let (says, said) = channel();
            let (far, desk) = (Arc::new(Far::default()), Arc::new(Shared::new(says)));
            far.place(true);
            far.comes();
            let (own, to) = (desk.clone(), far.clone());
            std::thread::spawn(move || {
                while let Some(rate) = own.wanted() {
                    song(&own, &to, rate);
                    to.rest(TURN);
                }
            });
            Tv {
                far,
                desk,
                said,
                id: 0,
                given: 0,
                held: false,
                ends: 0,
                loud: 1.0,
                firsts: vec![],
            }
        }

        /// Of this many frames, each with its number in thousands.
        fn song(&self, thousands: usize) {
            let turn = self.desk.begin(&Stream {
                form: Form::Flac,
                starts: true,
                waits: false,
                // Once all of it is there: then each piece is a whole one.
                enough: usize::MAX,
                host: None,
                port: 9000,
                request: vec![],
            });
            let desk = self.desk.clone();
            let frames: Vec<[f32; 2]> = (0..thousands * 1000)
                .map(|n| [(n / 1000) as f32 / 32768.0; 2])
                .collect();
            std::thread::spawn(move || {
                let mut puts = Puts {
                    desk: &desk,
                    turn,
                    good: false,
                };
                puts.rate(RATE);
                puts.frames(&frames);
                desk.whole(turn, true);
            });
        }

        fn hear(&mut self) {
            for told in self.far.take() {
                match told["t"].as_str().unwrap() {
                    "drop" => {
                        (self.id, self.given) = (told["id"].as_u64().unwrap(), 0);
                        self.firsts.clear();
                    }
                    "pcm" => {
                        assert_eq!(
                            (&told["id"], &told["rate"]),
                            (&self.id.into(), &RATE.into())
                        );
                        let data = told["data"].as_str().unwrap();
                        self.given += (data.len() / 4 * 3 / 4) as u64;
                        // Two bytes are the first three digits.
                        let digit = |c: u8| {
                            let all =
                                b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
                            all.iter().position(|d| *d == c).unwrap() as i32
                        };
                        let bits = data.bytes().take(3).fold(0, |b, c| b << 6 | digit(c));
                        self.firsts.push(bits >> 10 & 255 | (bits >> 2 & 255) << 8);
                    }
                    "hold" => self.held = told["on"].as_bool().unwrap(),
                    "loud" => self.loud = told["to"].as_f64().unwrap(),
                    "end" => self.ends += 1,
                    other => panic!("{other}"),
                }
            }
        }

        fn until(&mut self, what: &str, is: impl Fn(&Tv) -> bool) {
            let by = Instant::now() + Duration::from_secs(10);
            loop {
                self.hear();
                if is(self) {
                    return;
                }
                assert!(Instant::now() < by, "{what}: {}", self.given);
                std::thread::sleep(Duration::from_millis(2));
            }
        }

        fn events(&self) -> Vec<String> {
            let events = self.said.try_iter().filter_map(|h| match h {
                Heard::Event(event, _) => Some(String::from_utf8(event.to_vec()).unwrap()),
                _ => None,
            });
            events.collect()
        }
    }

    impl Drop for Tv {
        fn drop(&mut self) {
            self.desk.close();
        }
    }

    #[test]
    fn a_tv_is_given_two_seconds_and_more_as_it_hears_them() {
        let mut tv = Tv::new();
        tv.desk.loud([0.25, 0.5]);
        tv.song(200);
        // Ten pieces are 90 thousand, and one more would be over two seconds.
        tv.until("it is full", |t| t.given == 90_000);
        std::thread::sleep(TURN * 2);
        tv.hear();
        assert_eq!(
            (tv.given, tv.held, tv.loud, tv.ends),
            (90_000, false, 0.5, 0)
        );
        assert_eq!(tv.firsts[..3], [0, 9, 18], "it is not made quieter here");
        // The server is not told of a song before that is heard.
        assert!(!tv.events().contains(&"STMs".to_string()));
        assert_eq!(tv.desk.state().heard, 0);
        tv.far.tells(tv.id, 24_000);
        tv.until("there is more", |t| t.given == 117_000);
        assert_eq!(tv.desk.state().heard, 500);
        assert!(tv.events().contains(&"STMs".to_string()));
        // What is in its hand stays there over a pause.
        tv.desk.pause(0);
        tv.until("it rests", |t| t.held);
        tv.desk.go(0);
        tv.until("it goes on", |t| !t.held);
        assert_eq!(tv.given, 117_000);
        for _ in 0..3 {
            tv.far.tells(tv.id, tv.given);
            std::thread::sleep(TURN * 2);
            tv.hear();
        }
        tv.until("all is there", |t| t.given == 200_000 && t.ends == 1);
        tv.far.tells(tv.id, 200_000);
        tv.until("it is over", |t| t.held);
        assert!(tv.events().contains(&"STMu".to_string()));
    }

    #[test]
    fn what_is_to_be_silent_is_not_what_was_heard_before() {
        let mut tv = Tv::new();
        tv.song(200);
        tv.until("it is full", |t| t.given == 90_000);
        // 14 400 frames of it.
        tv.desk.pause(300);
        tv.far.tells(tv.id, 30_000);
        tv.until("there is more", |t| t.given == 126_000);
        assert_eq!(tv.firsts[9..], [81, 0, 0, 93, 102]);
    }

    #[test]
    fn what_a_tv_did_not_hear_is_there_when_it_is_back() {
        let mut tv = Tv::new();
        tv.song(200);
        tv.until("it is full", |t| t.given == 90_000);
        tv.far.tells(tv.id, 30_000);
        tv.until("there is more", |t| t.given > 90_000);
        tv.far.goes();
        std::thread::sleep(TURN * 2);
        tv.far.comes();
        tv.until("it begins anew", |t| t.given >= 81_000);
        assert_eq!(tv.firsts[0], 30, "from where it was");
        // The server wants another song, and nothing of this one is heard any more.
        let before = tv.id;
        tv.desk.stop();
        tv.song(20);
        tv.until("the next is there", |t| t.id != before && t.given == 20_000);
        assert_eq!(tv.firsts[0], 0);
    }
}
