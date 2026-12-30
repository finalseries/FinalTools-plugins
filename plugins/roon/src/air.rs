//! The way of the sound to a TV that shows what plays ([`crate::cast`]): the one who has the music puts it here, piece by
//! piece, and the one who speaks with the TV takes it from here and says how far it was heard. Nothing of it is compressed. It
//! goes over the connection there is to the TV, so that nobody has to be let in here.

use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::lock;
use crate::socket::base64;

/// So much is given to the TV before it is to be heard. A network that stops for a moment is not heard then, and a pause is
/// all the same, which the TV makes by itself.
pub const AHEAD: Duration = Duration::from_secs(2);
/// So many frames at a time. In a message they are a third larger, and the TV takes 64 KB.
pub const PIECE: usize = 9000;
/// How often there is a look at how far it was heard.
pub const TURN: Duration = Duration::from_millis(100);
/// Without a word from the TV for this long it is not counted on where it is.
const COUNTS: f64 = 0.5;

/// Where it is to be heard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    /// On this computer.
    Here,
    /// On the TV, which is not there just now: not here either meanwhile.
    Nowhere,
    There,
}

/// How far what was put here with one number was heard.
#[derive(Clone, Copy, Debug)]
pub struct Heard {
    pub frames: u64,
    /// When that was told, and whether it went on since the time before.
    since: Instant,
    moves: bool,
}

impl Heard {
    /// The seconds that were heard by now, with so many frames a second.
    pub fn seconds(&self, rate: u32) -> f64 {
        let gone = match self.moves {
            true => self.since.elapsed().as_secs_f64().min(COUNTS),
            false => 0.0,
        };
        self.frames as f64 / f64::from(rate.max(1)) + gone
    }
}

struct Own {
    /// It is for the TV, there or not.
    wanted: bool,
    /// The page listens, and can play it.
    there: bool,
    /// Goes up each time that nothing of what was put here before is wanted any more. The page knows it by this.
    id: u64,
    says: Vec<Value>,
    heard: Heard,
    /// What the page was told with this number.
    held: Option<bool>,
    loud: Option<f32>,
    /// How loud the TV itself is, of one, and whether muted. None while that is not known, or not to be changed.
    volume: Option<(f64, bool)>,
    turns: Option<(f64, bool)>,
}

impl Own {
    fn anew(&mut self) {
        self.id += 1;
        (self.held, self.loud) = (None, None);
        self.heard = Heard {
            frames: 0,
            since: Instant::now(),
            moves: false,
        };
        self.says.clear();
    }

    /// Whether this number is what is heard.
    fn is(&self, id: u64) -> bool {
        self.wanted && self.there && self.id == id
    }
}

pub struct Far {
    own: Mutex<Own>,
    bell: Condvar,
}

impl Default for Far {
    fn default() -> Far {
        Far {
            own: Mutex::new(Own {
                wanted: false,
                there: false,
                // Another one than a FinalTools before this had, whose page may still be there. A page counts up to 2^53.
                id: crate::random() as u64 >> 12,
                says: Vec::new(),
                heard: Heard {
                    frames: 0,
                    since: Instant::now(),
                    moves: false,
                },
                held: None,
                loud: None,
                volume: None,
                turns: None,
            }),
            bell: Condvar::new(),
        }
    }
}

impl Far {
    /// It is for the TV from here on, or for this computer.
    pub fn place(&self, on: bool) {
        let mut own = lock(&self.own);
        if own.wanted != on {
            self.silence(&mut own, None);
            own.wanted = on;
        }
        self.bell.notify_all();
    }

    pub fn at(&self) -> At {
        let own = lock(&self.own);
        match (own.wanted, own.there) {
            (false, _) => At::Here,
            (true, false) => At::Nowhere,
            (true, true) => At::There,
        }
    }

    fn silence(&self, own: &mut Own, from: Option<f64>) {
        own.anew();
        if own.there {
            let mut drop = json!({"t": "drop", "id": own.id});
            if let Some(from) = from {
                drop["at"] = json!((from * 1000.0).round() as u64);
            }
            own.says.push(drop);
        }
    }

    // For the one who has the music.

    /// Nothing of what was put here before is wanted any more. The number for what comes now; none while there is no TV. With
    /// `from`, where in the song that begins, the words there go by what is heard.
    pub fn begin(&self, from: Option<f64>) -> Option<u64> {
        let mut own = lock(&self.own);
        if !own.wanted || !own.there {
            return None;
        }
        self.silence(&mut own, from);
        self.bell.notify_all();
        Some(own.id)
    }

    /// Nothing of what has this number is wanted any more.
    pub fn over(&self, id: u64) {
        let mut own = lock(&self.own);
        if own.is(id) {
            self.silence(&mut own, None);
        }
    }

    pub fn give(&self, id: u64, rate: u32, frames: &[[f32; 2]]) {
        let whole = |sample: &f32| (sample * 32768.0).round().clamp(-32768.0, 32767.0) as i16;
        for piece in frames.chunks(PIECE) {
            let bytes: Vec<u8> = piece
                .iter()
                .flatten()
                .flat_map(|s| whole(s).to_le_bytes())
                .collect();
            let piece = json!({"t": "pcm", "id": id, "rate": rate, "data": base64(&bytes)});
            let mut own = lock(&self.own);
            if own.is(id) {
                own.says.push(piece);
            }
        }
    }

    /// There comes no more of it for now: what there is is heard, however little that is.
    pub fn end(&self, id: u64) {
        let mut own = lock(&self.own);
        if own.is(id) {
            own.says.push(json!({"t": "end", "id": id}));
        }
    }

    pub fn hold(&self, id: u64, on: bool) {
        let mut own = lock(&self.own);
        if own.is(id) && own.held.replace(on) != Some(on) {
            own.says.push(json!({"t": "hold", "on": on}));
        }
    }

    /// Made quieter by this, as a part.
    pub fn loud(&self, id: u64, to: f32) {
        let mut own = lock(&self.own);
        if own.is(id) && own.loud.replace(to) != Some(to) {
            own.says.push(json!({"t": "loud", "to": to}));
        }
    }

    /// How far that was heard. None when the TV has nothing of it any more.
    pub fn heard(&self, id: u64) -> Option<Heard> {
        let own = lock(&self.own);
        own.is(id).then_some(own.heard)
    }

    pub fn volume(&self) -> Option<(f64, bool)> {
        lock(&self.own).volume
    }

    /// The TV itself is to be so loud.
    pub fn turn(&self, part: f64, muted: bool) {
        let mut own = lock(&self.own);
        if own.there {
            own.turns = Some((part.clamp(0.0, 1.0), muted));
        }
    }

    /// Waits a moment, or until something happens.
    pub fn rest(&self, long: Duration) {
        let own = lock(&self.own);
        drop(self.bell.wait_timeout(own, long));
    }

    // For the one who speaks with the TV.

    /// A page listens that knows nothing yet.
    pub fn comes(&self) {
        let mut own = lock(&self.own);
        own.there = true;
        self.silence(&mut own, None);
        self.bell.notify_all();
    }

    /// The page is not there any more, or not to be spoken with just now.
    pub fn goes(&self) {
        let mut own = lock(&self.own);
        if std::mem::take(&mut own.there) {
            own.anew();
        }
        (own.volume, own.turns) = (None, None);
        self.bell.notify_all();
    }

    /// What the page is to be told.
    pub fn take(&self) -> Vec<Value> {
        std::mem::take(&mut lock(&self.own).says)
    }

    pub fn turns(&self) -> Option<(f64, bool)> {
        lock(&self.own).turns.take()
    }

    /// The page heard so many frames of what has this number.
    pub fn tells(&self, id: u64, frames: u64) {
        let mut own = lock(&self.own);
        if own.is(id) {
            own.heard = Heard {
                frames: frames.max(own.heard.frames),
                since: Instant::now(),
                moves: frames > own.heard.frames && own.held != Some(true),
            };
            self.bell.notify_all();
        }
    }

    pub fn is_loud(&self, volume: Option<(f64, bool)>) {
        lock(&self.own).volume = volume;
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// The kinds of what the page is told.
    pub fn told(far: &Far) -> Vec<String> {
        let all = far.take();
        all.iter()
            .map(|t| t["t"].as_str().unwrap().into())
            .collect()
    }

    #[test]
    fn it_is_for_a_tv_that_is_there_and_for_nobody_else_meanwhile() {
        let far = Far::default();
        assert_eq!((far.at(), far.begin(None)), (At::Here, None));
        far.place(true);
        assert_eq!((far.at(), far.begin(None)), (At::Nowhere, None));
        far.comes();
        assert_eq!((far.at(), told(&far)), (At::There, vec!["drop".into()]));
        let id = far.begin(Some(12.3456)).unwrap();
        far.give(id, 48000, &[[0.5, -1.0], [2.0, 0.0]]);
        far.hold(id, false);
        far.hold(id, false);
        far.loud(id, 0.5);
        far.end(id);
        let all = far.take();
        assert_eq!(all[0], json!({"t": "drop", "id": id, "at": 12346}));
        // 0x4000, -0x8000, no more than there is, and nothing.
        let data = base64(&[0, 0x40, 0, 0x80, 0xff, 0x7f, 0, 0]);
        assert_eq!(
            all[1],
            json!({"t": "pcm", "id": id, "rate": 48000, "data": data})
        );
        assert_eq!(
            all[2..],
            [
                json!({"t": "hold", "on": false}),
                json!({"t": "loud", "to": 0.5}),
                json!({"t": "end", "id": id}),
            ]
        );
        far.tells(id, 2);
        assert_eq!(far.heard(id).unwrap().frames, 2);
        // What is late is of nothing that is wanted.
        let next = far.begin(None).unwrap();
        far.tells(id, 9);
        far.give(id, 48000, &[[0.0; 2]]);
        assert!(far.heard(id).is_none() && far.heard(next).unwrap().frames == 0);
        assert_eq!(told(&far), ["drop"]);
        far.goes();
        assert_eq!((far.at(), far.heard(next).is_none()), (At::Nowhere, true));
        far.comes();
        far.place(false);
        assert_eq!((far.at(), told(&far)), (At::Here, vec!["drop".into()]));
    }

    #[test]
    fn a_long_piece_goes_in_messages_that_a_tv_takes() {
        let far = Far::default();
        far.place(true);
        far.comes();
        let id = far.begin(None).unwrap();
        far.take();
        far.give(id, 192_000, &vec![[0.1; 2]; PIECE * 2 + 1]);
        let all = far.take();
        assert_eq!(all.len(), 3);
        assert!(all[0].to_string().len() < 50_000);
    }
}
