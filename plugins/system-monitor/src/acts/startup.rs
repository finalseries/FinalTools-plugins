//! Switches one of those that Windows starts for every account. What was shown of it goes with it as a seal, and it is only
//! switched when it is still that.

use super::{hex, is_name, of_hex, Outcome, LONGEST};
use crate::startup::change::{switch_for_all, Outcome as Came, Seen, Why};
use crate::startup::digest::seal;
use crate::startup::switch::{Saved, BINARY, LONG};
use crate::startup::sys::{is_refusal, Roots};
use crate::startup::{Key, Origin, What};

pub const WORD: &str = "switch-startup";

/// What Windows takes of the name of a value.
const NAME: usize = 16_383;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Switch {
    key: Key,
    to_off: bool,
    saved: Saved,
    seal: [u8; 32],
}

/// Why it cannot be given to a program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoSwitch {
    /// It is none of those, or what it is was not read.
    Unread,
    /// Its name is longer than what a program can be given.
    TooLong,
}

/// Nothing is kept of it, so it need not be another one each time.
fn sealed(what: &What) -> Option<[u8; 32]> {
    seal(&[0; 16], what)
}

fn bytes(of: &[u8]) -> String {
    of.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn of_bytes<const N: usize>(of: &str) -> Option<[u8; N]> {
    let is_well = of.len() == 2 * N && of.bytes().all(|b| b.is_ascii_hexdigit());
    let mut out = [0; N];
    for (to, from) in out
        .iter_mut()
        .zip(of.as_bytes().chunks(2).filter(|_| is_well))
    {
        *to = u8::from_str_radix(std::str::from_utf8(from).ok()?, 16).ok()?;
    }
    is_well.then_some(out)
}

impl Switch {
    pub fn new(seen: &Seen, to_off: bool) -> Result<Switch, NoSwitch> {
        let is_known = match &seen.saved {
            Saved::None => true,
            Saved::Value(kind, of) => *kind == BINARY && of.len() == LONG,
        };
        let is_its = is_known && seen.key.origin.is_machine();
        let own = Switch {
            key: seen.key.clone(),
            to_off,
            saved: seen.saved.clone(),
            seal: sealed(&seen.what)
                .filter(|_| is_its)
                .ok_or(NoSwitch::Unread)?,
        };
        match own.written().len() <= LONGEST {
            true => Ok(own),
            false => Err(NoSwitch::TooLong),
        }
    }

    pub fn written(&self) -> String {
        let saved = match &self.saved {
            Saved::None => "none".to_owned(),
            Saved::Value(_, of) => bytes(of),
        };
        let to = if self.to_off { "off" } else { "on" };
        let (place, name) = (self.key.origin.key(), hex(&self.key.name));
        format!("{WORD} {to} {place} {name} {saved} {}", bytes(&self.seal))
    }

    pub fn read(with: &[String]) -> Option<Switch> {
        let [to, place, name, saved, seal] = with else {
            return None;
        };
        let origin = Origin::of(place).filter(|of| of.is_machine())?;
        let name = of_hex(name).filter(|name| is_name(name, NAME))?;
        Some(Switch {
            key: Key::new(origin, &name),
            to_off: match to.as_str() {
                "off" => true,
                "on" => false,
                _ => return None,
            },
            saved: match saved.as_str() {
                "none" => Saved::None,
                saved => Saved::of(&of_bytes::<LONG>(saved)?),
            },
            seal: of_bytes(seal)?,
        })
    }

    pub fn does(self) -> Outcome {
        self.does_in(&Roots::of_windows())
    }

    fn does_in(self, roots: &Roots) -> Outcome {
        let is_it = |what: &What| sealed(what) == Some(self.seal);
        let came = switch_for_all(roots, &self.key, self.saved.clone(), self.to_off, is_it);
        match came {
            Came::Done => Outcome::Done,
            Came::Unsure(_) => Outcome::Unsure,
            Came::Unchanged(why) => match why {
                Why::Gone | Why::Other | Why::Switched => Outcome::Changed,
                Why::Busy => Outcome::Busy,
                Why::Refused(code) if is_refusal(code) => Outcome::Failed(5),
                _ => Outcome::NotDone,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::startup::switch::{off, ON};
    use crate::startup::sys::TEXT;

    fn folder(name: &str) -> std::path::PathBuf {
        let own = format!("sm-acts-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(own);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn key(origin: Origin, name: &str) -> Key {
        Key::new(origin, &name.encode_utf16().collect::<Vec<u16>>())
    }

    fn command(of: &str) -> Vec<u8> {
        let units = of.encode_utf16().chain([0]);
        units.flat_map(u16::to_le_bytes).collect()
    }

    fn seen(key: &Key, of: &str, saved: Saved) -> Seen {
        Seen {
            key: key.clone(),
            what: What::Value(TEXT, command(of).into()),
            saved,
        }
    }

    fn told(of: &Switch) -> Vec<String> {
        let all = of.written();
        all.split(' ').skip(1).map(str::to_owned).collect()
    }

    #[test]
    fn it_arrives_as_it_was_sent_and_nothing_else_does() {
        let key = key(Origin::MachineRun, "a \"b\" 服务");
        for saved in [Saved::None, Saved::of(&ON), Saved::of(&off(9))] {
            for to_off in [true, false] {
                let of = Switch::new(&seen(&key, "x", saved.clone()), to_off).unwrap();
                let all = told(&of);
                assert_eq!(Switch::read(&all), Some(of));
                for (n, other) in [
                    (0, "maybe"),
                    (1, "user-run"),
                    (1, "package"),
                    (2, ""),
                    (2, "0000"),
                    (3, "02"),
                    (4, "ab"),
                    (4, ""),
                ] {
                    let mut all = all.clone();
                    all[n] = other.to_owned();
                    assert_eq!(Switch::read(&all), None, "{n} {other}");
                }
                assert_eq!(Switch::read(&all[1..]), None);
            }
        }
        // One of the person's own needs nobody else, and one that was not read cannot be told from another.
        let own = self::key(Origin::UserRun, "a");
        let unread = Err(NoSwitch::Unread);
        assert_eq!(Switch::new(&seen(&own, "x", Saved::None), true), unread);
        let mut none = seen(&key, "x", Saved::None);
        none.what = What::Unknown;
        assert_eq!(Switch::new(&none, true), unread);
        let odd = seen(&key, "x", Saved::of(&[2, 0]));
        assert_eq!(Switch::new(&odd, true), unread);
    }

    #[test]
    fn one_whose_name_is_too_long_is_known_before_windows_asks() {
        let long = |count: usize| {
            let key = key(Origin::MachineRun32, &"n".repeat(count));
            Switch::new(&seen(&key, "x", Saved::of(&ON)), true)
        };
        // Four letters for each of its own.
        let most = (1..NAME).rev().find(|n| long(*n).is_ok()).unwrap();
        assert!((7900..8000).contains(&most), "{most}");
        let of = long(most).unwrap();
        assert!(of.written().len() <= LONGEST);
        assert_eq!(Switch::read(&told(&of)), Some(of));
        for count in [most + 1, 8192, NAME] {
            assert_eq!(long(count), Err(NoSwitch::TooLong));
        }
    }

    #[test]
    fn one_for_every_account_is_switched_off_and_on_again() {
        let folder = folder("switch");
        let roots = Roots::apart(&folder);
        for origin in [Origin::MachineRun, Origin::MachineRun32] {
            let (key, other) = (key(origin, "a"), self::key(origin, "b"));
            let of = command("one.exe");
            roots.plant(&key, Some((TEXT, &of)));
            roots.plant(&other, Some((TEXT, &of)));

            // By the same door that is for the person's own it does not go.
            assert!(roots.set(&key, &Saved::of(&ON)).is_err());

            let to = Switch::new(&seen(&key, "one.exe", Saved::None), true).unwrap();
            assert_eq!(to.clone().does_in(&roots), Outcome::Done);
            let saved = roots.saved(&key).unwrap();
            assert_eq!(
                saved.switch(),
                crate::startup::switch::Switch::Off,
                "{saved:?}"
            );
            assert_eq!(roots.saved(&other), Ok(Saved::None));
            assert_eq!(roots.value(&key).unwrap().unwrap().bytes, Some(of.clone()));

            // What was shown is not so any more.
            assert_eq!(to.does_in(&roots), Outcome::Changed);

            let back = Switch::new(&seen(&key, "one.exe", saved.clone()), false).unwrap();
            assert_eq!(back.clone().does_in(&roots), Outcome::Done);
            let now = roots.saved(&key).unwrap().switch();
            assert_eq!(now, crate::startup::switch::Switch::On);
            assert_eq!(back.does_in(&roots), Outcome::Changed);
        }
        drop(roots);
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn another_one_of_its_name_is_left_as_it_is() {
        let folder = folder("other");
        let roots = Roots::apart(&folder);
        let key = key(Origin::MachineRun, "a");
        roots.plant(&key, Some((TEXT, &command("two.exe"))));
        let to = Switch::new(&seen(&key, "one.exe", Saved::None), true).unwrap();
        assert_eq!(to.clone().does_in(&roots), Outcome::Changed);
        roots.plant(&key, None);
        assert_eq!(to.does_in(&roots), Outcome::Changed);
        assert_eq!(roots.saved(&key), Ok(Saved::None));
        drop(roots);
        let _ = std::fs::remove_dir_all(folder);
    }
}
