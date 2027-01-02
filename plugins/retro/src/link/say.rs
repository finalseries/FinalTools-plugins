//! What the two computers say to each other, each in one packet, and how that is sealed. A packet may be lost, come twice or come
//! late: each says all that is needed to go on, and is said again until it was heard.

use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, CHACHA20_POLY1305, NONCE_LEN};
use ring::hmac;
use ring::rand::{SecureRandom, SystemRandom};

use super::code::Secret;
use crate::edition::Make;

/// Of what is said here and of how the games are run. Two with another one cannot play together.
pub const VERSION: u16 = 2;
/// How much of a save is in one packet. All of it is smaller than what every network takes.
pub const PART: usize = 1024;
/// How many pictures' buttons are said at once at most.
pub const MANY: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packet {
    /// Which run of the program says it, and to which. 0: not known yet.
    pub from: u64,
    pub to: u64,
    /// Each has a higher one than those before.
    pub number: u32,
    /// The sender's clock in milliseconds, the last one it heard from the other, and how long ago that was.
    pub sent: u32,
    pub heard: Option<(u32, u16)>,
    pub say: Say,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Say {
    Meet(Meet),
    /// Of the save, from this part on.
    Part(u16, Vec<u8>),
    Keys(Keys),
    /// It ends here, and why.
    Bye(Bye),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meet {
    pub version: u16,
    /// What the sender's game is known by.
    pub game: [u8; 12],
    /// How long its save is when it is packed, and what the save is known by.
    pub size: u32,
    pub sum: [u8; 8],
    /// How many parts of the other's save it has.
    pub has: u16,
    /// What time it is where the sender is, in milliseconds. Only that of the room counts.
    pub clock: i64,
    /// How many seconds the clock of its cartridge is behind that.
    pub late: i64,
    /// How many pictures later buttons are felt. The room says it when all is there: then it begins.
    pub delay: u8,
    /// What its game says of itself.
    pub make: Make,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Keys {
    /// How many times the sender stopped or went on, and how many times the other one did by what it heard.
    pub turn: u32,
    pub saw: u32,
    /// The picture that it is at, and the first whose buttons it does not have of the other.
    pub at: u32,
    pub needs: u32,
    /// The buttons of these pictures, from the first on.
    pub first: u32,
    pub down: Vec<u16>,
    /// What everything was known by at a picture.
    pub mark: Option<(u32, u64)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bye {
    /// The person ended it.
    Ends,
    /// The other's game is not there. What the sender plays, if that is the same game in another edition.
    Lacks(Option<Make>),
    Version,
    /// The two went different ways.
    Apart,
    /// The saves do not get through.
    Stuck,
    /// Nothing came of the other one for too long. Nobody ended it.
    Gone,
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (first, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(*first)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take().map(u8::from_le_bytes)
    }

    fn u16(&mut self) -> Option<u16> {
        self.take().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.take().map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Option<u64> {
        self.take().map(u64::from_le_bytes)
    }

    fn make(&mut self) -> Option<Make> {
        Some(Make {
            title: self.take()?,
            code: self.take()?,
            number: self.u8()?,
        })
    }
}

fn write_make(to: &mut Vec<u8>, make: &Make) {
    to.extend(make.title);
    to.extend(make.code);
    to.push(make.number);
}

impl Packet {
    fn write(&self) -> Vec<u8> {
        let mut to = Vec::with_capacity(PART + 64);
        to.extend(self.from.to_le_bytes());
        to.extend(self.to.to_le_bytes());
        to.extend(self.number.to_le_bytes());
        to.extend(self.sent.to_le_bytes());
        to.push(self.heard.is_some().into());
        let (heard, ago) = self.heard.unwrap_or_default();
        to.extend(heard.to_le_bytes());
        to.extend(ago.to_le_bytes());
        match &self.say {
            Say::Meet(m) => {
                to.push(0);
                to.extend(m.version.to_le_bytes());
                to.extend(m.game);
                to.extend(m.size.to_le_bytes());
                to.extend(m.sum);
                to.extend(m.has.to_le_bytes());
                to.extend(m.clock.to_le_bytes());
                to.extend(m.late.to_le_bytes());
                to.push(m.delay);
                write_make(&mut to, &m.make);
            }
            Say::Part(at, bytes) => {
                to.push(1);
                to.extend(at.to_le_bytes());
                to.extend(bytes);
            }
            Say::Keys(k) => {
                to.push(2);
                to.push(k.mark.is_some().into());
                to.extend(k.turn.to_le_bytes());
                to.extend(k.saw.to_le_bytes());
                to.extend(k.at.to_le_bytes());
                to.extend(k.needs.to_le_bytes());
                let (at, mark) = k.mark.unwrap_or_default();
                to.extend(at.to_le_bytes());
                to.extend(mark.to_le_bytes());
                to.extend(k.first.to_le_bytes());
                for down in k.down.iter().take(MANY) {
                    to.extend(down.to_le_bytes());
                }
            }
            Say::Bye(why) => {
                let number = match why {
                    Bye::Ends => 0,
                    Bye::Lacks(_) => 1,
                    Bye::Version => 2,
                    Bye::Apart => 3,
                    Bye::Stuck => 4,
                    Bye::Gone => 5,
                };
                to.extend([3, number]);
                if let Bye::Lacks(Some(near)) = why {
                    write_make(&mut to, near);
                }
            }
        }
        to
    }

    fn read(bytes: &[u8]) -> Option<Packet> {
        let mut r = Reader(bytes);
        let (from, to, number, sent) = (r.u64()?, r.u64()?, r.u32()?, r.u32()?);
        let (knows, heard, ago) = (r.u8()?, r.u32()?, r.u16()?);
        let say = match r.u8()? {
            0 => {
                let version = r.u16()?;
                Say::Meet(Meet {
                    version,
                    game: r.take()?,
                    size: r.u32()?,
                    sum: r.take()?,
                    has: r.u16()?,
                    clock: r.u64()? as i64,
                    late: r.u64()? as i64,
                    delay: r.u8()?,
                    // An older one says less. It is still to be told that it is older.
                    make: match version {
                        VERSION => r.make()?,
                        _ => Make::default(),
                    },
                })
            }
            1 => {
                let at = r.u16()?;
                (1..=PART).contains(&r.0.len()).then_some(())?;
                Say::Part(at, std::mem::take(&mut r.0).into())
            }
            2 => {
                let marked = r.u8()? != 0;
                let (turn, saw) = (r.u32()?, r.u32()?);
                let (at, needs) = (r.u32()?, r.u32()?);
                let mark = (r.u32()?, r.u64()?);
                let first = r.u32()?;
                let (down, rest) = std::mem::take(&mut r.0).as_chunks::<2>();
                (rest.is_empty() && down.len() <= MANY).then_some(())?;
                Say::Keys(Keys {
                    turn,
                    saw,
                    at,
                    needs,
                    first,
                    down: down.iter().map(|d| u16::from_le_bytes(*d)).collect(),
                    mark: marked.then_some(mark),
                })
            }
            3 => Say::Bye(match r.u8()? {
                0 => Bye::Ends,
                1 => Bye::Lacks(match r.0.is_empty() {
                    true => None,
                    false => Some(r.make()?),
                }),
                2 => Bye::Version,
                3 => Bye::Apart,
                4 => Bye::Stuck,
                5 => Bye::Gone,
                _ => return None,
            }),
            _ => return None,
        };
        // A newer one may say more when they meet: then it is still to be told that it is newer.
        let more = !r.0.is_empty() && !matches!(&say, Say::Meet(m) if m.version != VERSION);
        (!more).then_some(Packet {
            from,
            to,
            number,
            sent,
            heard: (knows != 0).then_some((heard, ago)),
            say,
        })
    }
}

/// Seals what one of the two says, and opens what the other said. Each has a key of its own, so nothing that one said can be given
/// back to it as the other's.
pub struct Seal {
    own: LessSafeKey,
    others: LessSafeKey,
    random: SystemRandom,
}

impl Seal {
    /// `room`: for whoever has the room, not for who was invited.
    pub fn new(secret: &Secret, room: bool) -> Seal {
        let all = hmac::Key::new(hmac::HMAC_SHA256, secret);
        let key = |who: &str| {
            let key = hmac::sign(&all, who.as_bytes());
            LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, key.as_ref()).expect("32 bytes"))
        };
        let (own, others) = match room {
            true => ("room", "guest"),
            false => ("guest", "room"),
        };
        Seal {
            own: key(own),
            others: key(others),
            random: SystemRandom::new(),
        }
    }

    pub fn close(&self, packet: &Packet) -> Option<Vec<u8>> {
        let mut nonce = [0; NONCE_LEN];
        // By chance each time: the key may have been used before, by a run that ended.
        self.random.fill(&mut nonce).ok()?;
        let mut inside = packet.write();
        let nonce_of = Nonce::assume_unique_for_key(nonce);
        self.own
            .seal_in_place_append_tag(nonce_of, Aad::empty(), &mut inside)
            .ok()?;
        let mut all = nonce.to_vec();
        all.append(&mut inside);
        Some(all)
    }

    pub fn open(&self, bytes: &[u8]) -> Option<Packet> {
        let (nonce, inside) = bytes.split_first_chunk()?;
        let mut inside = inside.to_vec();
        let nonce = Nonce::assume_unique_for_key(*nonce);
        let inside = self.others.open_in_place(nonce, Aad::empty(), &mut inside);
        Packet::read(inside.ok()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edition::tests::make;

    fn all() -> Vec<Say> {
        vec![
            Say::Meet(Meet {
                version: VERSION,
                game: [3; 12],
                size: 70_000,
                sum: [5; 8],
                has: 12,
                clock: -5,
                late: -7,
                delay: 4,
                make: make("HILL", "AHSE", 1),
            }),
            Say::Part(7, vec![9; PART]),
            Say::Keys(Keys {
                turn: 3,
                saw: 2,
                at: 1000,
                needs: 998,
                first: 990,
                down: (0..MANY as u16).collect(),
                mark: Some((960, 1 << 60)),
            }),
            Say::Keys(Keys::default()),
            Say::Bye(Bye::Apart),
            Say::Bye(Bye::Stuck),
            Say::Bye(Bye::Gone),
            Say::Bye(Bye::Lacks(None)),
            Say::Bye(Bye::Lacks(Some(make("HILL", "AHSP", 0)))),
        ]
    }

    fn packet(say: Say) -> Packet {
        Packet {
            from: 1,
            to: 2,
            number: 3,
            sent: 4,
            heard: Some((5, 6)),
            say,
        }
    }

    #[test]
    fn what_is_said_is_heard_by_the_other_alone() {
        let (room, guest) = (Seal::new(&[1; 16], true), Seal::new(&[1; 16], false));
        let stranger = Seal::new(&[2; 16], false);
        for say in all() {
            let packet = packet(say);
            let sealed = room.close(&packet).unwrap();
            assert!(sealed.len() <= 1200, "{}", sealed.len());
            assert_eq!(guest.open(&sealed), Some(packet));
            assert_eq!(room.open(&sealed), None);
            assert_eq!(stranger.open(&sealed), None);
            let mut changed = sealed.clone();
            *changed.last_mut().unwrap() ^= 1;
            assert_eq!(guest.open(&changed), None);
            assert_eq!(guest.open(&sealed[..10]), None);
        }
    }

    #[test]
    fn what_is_cut_off_is_nothing() {
        for say in all() {
            let whole = packet(say).write();
            for end in 0..whole.len() {
                // A part and the buttons may be shorter. Nothing breaks.
                let _ = Packet::read(&whole[..end]);
            }
            assert!(Packet::read(&whole).is_some());
        }
        let mut long = packet(Say::Bye(Bye::Ends)).write();
        long.push(0);
        assert_eq!(Packet::read(&long), None);
    }

    #[test]
    fn an_older_and_a_newer_one_are_still_heard() {
        let Say::Meet(meet) = all().remove(0) else {
            unreachable!()
        };
        let of = |version| {
            packet(Say::Meet(Meet {
                version,
                ..meet.clone()
            }))
            .write()
        };
        let mut older = of(VERSION - 1);
        older.truncate(older.len() - 17);
        let mut newer = of(VERSION + 1);
        newer.extend([1, 2, 3]);
        for (bytes, version) in [(older, VERSION - 1), (newer, VERSION + 1)] {
            let Some(Say::Meet(heard)) = Packet::read(&bytes).map(|p| p.say) else {
                panic!("{version} is not heard")
            };
            assert_eq!(heard.version, version);
        }
        // One of this version has to say all of it.
        let mut less = of(VERSION);
        less.pop();
        assert_eq!(Packet::read(&less), None);
    }
}
