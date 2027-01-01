//! Which device of now is the one of then (SM-REQ-1012). Of what Windows knows it by, only a number is kept that nothing can
//! be told from: it is made with a number nobody can guess, which is in the history itself, and slowly, so that whoever has
//! the history cannot try all the numbers a device might have.
#![allow(unsafe_code)]

use std::collections::hash_map::{Entry, HashMap};

use windows::Win32::Security::Cryptography::*;

use super::segment::Salt;
use super::{Key, Kind};
use crate::metrics::outside::Outside;
use crate::metrics::sys::plug::{By, Plugged};
use crate::source::{Lack, Shown};

/// How often it is gone over: about ten milliseconds, once for each device.
const TIMES: u64 = 20_000;

/// What makes a device the one it is.
#[derive(Clone, PartialEq, Eq, Hash)]
pub enum Is {
    /// An interface, by the number Windows gives it once and for all.
    Network(u128),
    /// By its path, or that with a number of its own.
    Always(String, Vec<u16>),
    /// Only as long as it is not taken out.
    Now(Plugged),
}

/// None as long as it is not known which it is: then nothing is said of it, as when it is not there.
pub fn disk(plugged: &Plugged, by: By, own: Shown<&Outside>) -> Option<Is> {
    let always = |own: &[u16]| Is::Always(plugged.path.to_lowercase(), own.into());
    match (by, own) {
        (By::Itself, _) => Some(always(&[])),
        (_, Shown::Value(own)) if !own.is_empty() => Some(always(own.kept())),
        // It has no number, and whoever changes it for another has to open the computer.
        (By::Place, Shown::Value(_)) => Some(always(&[])),
        // One that sleeps says it once it is awake.
        (_, Shown::Reading) => None,
        (_, Shown::Unavailable(Lack::Asleep | Lack::SleepUnknown | Lack::NoAnswer)) => None,
        _ => Some(Is::Now(plugged.clone())),
    }
}

pub fn card(plugged: &Plugged, by: By) -> Is {
    match by {
        By::Itself | By::Place => Is::Always(plugged.path.to_lowercase(), Vec::new()),
        By::Now => Is::Now(plugged.clone()),
    }
}

/// The numbers of the devices of one history.
pub struct Keys {
    salt: Salt,
    known: HashMap<(Kind, Is), u64>,
}

impl Keys {
    pub fn new(salt: Salt) -> Keys {
        Keys {
            salt,
            known: HashMap::new(),
        }
    }

    pub fn is_of(&self, salt: &Salt) -> bool {
        self.salt == *salt
    }

    /// None when Windows does not make it now. The next time it is tried again.
    pub fn of(&mut self, kind: Kind, is: Is) -> Option<Key> {
        self.of_by(kind, is, number)
    }

    fn of_by(
        &mut self,
        kind: Kind,
        is: Is,
        number: impl Fn(&Salt, Kind, &Is) -> Option<u64>,
    ) -> Option<Key> {
        let id = match self.known.entry((kind, is)) {
            Entry::Occupied(known) => *known.get(),
            Entry::Vacant(new) => {
                let id = number(&self.salt, kind, &new.key().1)?;
                *new.insert(id)
            }
        };
        Some(Key { kind, id })
    }

    /// Those of devices that are gone need not be known any longer than this.
    pub fn keep(&mut self, most: usize) {
        if self.known.len() > most {
            self.known.clear();
        }
    }
}

fn number(salt: &Salt, kind: Kind, is: &Is) -> Option<u64> {
    let mut of = vec![kind as u8];
    let mut text = |text: &str| text.encode_utf16().for_each(|u| of.extend(u.to_le_bytes()));
    match is {
        Is::Network(number) => of.extend(number.to_le_bytes()),
        Is::Always(path, own) => {
            text(path);
            // No path has a 0 in it.
            of.extend([0, 0]);
            own.iter().for_each(|u| of.extend(u.to_le_bytes()));
        }
        Is::Now(Plugged { path, since }) => {
            text(path);
            of.extend([0, 0, 0, 0]);
            of.extend(since.to_le_bytes());
        }
    }
    let mut out = [0; 8];
    let with = BCRYPT_HMAC_SHA256_ALG_HANDLE;
    // SAFETY: all outlive the call.
    let made = unsafe { BCryptDeriveKeyPBKDF2(with, Some(&of), Some(salt), TIMES, &mut out, 0) };
    made.is_ok().then(|| u64::from_le_bytes(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::outside::SHORT;

    fn plugged(path: &str, since: u64) -> Plugged {
        Plugged {
            path: path.into(),
            since,
        }
    }

    /// The disk of one minute and of another are the same one, or not.
    #[test]
    fn a_disk_goes_on_only_when_it_is_certainly_the_same() {
        let (a, b) = (Outside::of("A", SHORT), Outside::of("B", SHORT));
        let none = Outside::default();
        let of = |by, since, own| disk(&plugged("disk", since), by, own);
        use Shown::*;
        for by in [By::Place, By::Now] {
            assert!(of(by, 1, Value(&a)) == of(by, 2, Value(&a)));
            // Another of the same make in the same place.
            assert!(of(by, 1, Value(&a)) != of(by, 1, Value(&b)));
            for waits in [Reading, Unavailable(Lack::Asleep)] {
                assert!(of(by, 1, waits).is_none());
            }
        }
        assert!(of(By::Itself, 1, Reading) == of(By::Itself, 2, Unavailable(Lack::Asleep)));
        assert!(of(By::Place, 1, Value(&none)) == of(By::Place, 2, Value(&none)));
        assert!(of(By::Now, 1, Value(&none)) != of(By::Now, 2, Value(&none)));
        let refused = Unavailable(Lack::Denied);
        assert!(of(By::Place, 1, refused) != of(By::Place, 2, refused));
        let of = |by, since| card(&plugged("card", since), by);
        assert!(of(By::Place, 1) == of(By::Place, 2) && of(By::Now, 1) != of(By::Now, 2));
    }

    #[test]
    fn one_that_was_not_made_is_tried_again() {
        let mut keys = Keys::new([1; 16]);
        let is = || Is::Network(5);
        assert_eq!(keys.of_by(Kind::Network, is(), |_, _, _| None), None);
        let made = keys.of(Kind::Network, is());
        assert!(made.is_some());
        let never = |_: &Salt, _, _: &Is| panic!("it is known");
        assert_eq!(keys.of_by(Kind::Network, is(), never), made);
    }

    #[test]
    fn a_number_is_of_one_device_in_one_history() {
        let mut keys = Keys::new([1; 16]);
        let is = || Is::Always("disk".into(), vec![65]);
        let first = keys.of(Kind::Disk, is()).unwrap();
        assert_eq!(keys.of(Kind::Disk, is()), Some(first));
        assert_eq!(Keys::new([1; 16]).of(Kind::Disk, is()), Some(first));
        assert_ne!(Keys::new([2; 16]).of(Kind::Disk, is()), Some(first));
        let others = [
            (Kind::Card, is()),
            (Kind::Disk, Is::Always("disk".into(), vec![66])),
            (Kind::Disk, Is::Now(plugged("disk", 65))),
            (Kind::Network, Is::Network(1)),
            (Kind::Network, Is::Network(2)),
        ];
        let mut all = vec![first.id];
        all.extend(others.map(|(kind, is)| keys.of(kind, is).unwrap().id));
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), 6);
    }
}
