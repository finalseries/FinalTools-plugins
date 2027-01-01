//! What the graphics cards do, and which process has them do it (SM-REQ-318, 319, 332).

use std::collections::HashMap;
use std::time::Duration;

use super::identity::Identity;
use super::rate::share;
use super::sys::card::{self, Engines, Whole};
use super::sys::plug::{self, Card};
use super::sys::process::{NotOpen, Process, Rights};
use crate::source::{Lack, Shown};

#[derive(Clone, Debug, PartialEq)]
pub struct Load {
    /// Only the processor, acting as a card: it is not listed.
    pub is_software: bool,
    /// Of the busiest engine, from 0 to 1.
    pub usage: Shown<f64>,
    /// In bytes.
    pub dedicated: u64,
    pub shared: u64,
    /// Of its busiest engine, what each process has used.
    pub processes: HashMap<Identity, Shown<f64>>,
}

impl Load {
    fn of_software() -> Load {
        Load {
            is_software: true,
            usage: Shown::Unavailable(Lack::NotProvided),
            dedicated: 0,
            shared: 0,
            processes: HashMap::new(),
        }
    }
}

#[derive(Default)]
pub struct CardReader {
    is_software: Option<bool>,
    before: Option<Engines>,
    seen: HashMap<Identity, Option<Engines>>,
}

impl CardReader {
    pub fn read(
        &mut self,
        card: &Card,
        processes: &[Identity],
        gap: Duration,
    ) -> Result<Load, Lack> {
        #[cfg(feature = "trial")]
        if let Some(made) = crate::trial::fake::card(&card.plugged) {
            return made;
        }
        if self.is_software == Some(true) {
            return Ok(Load::of_software());
        }
        let read = super::read("cards", &card.plugged.path, || {
            // Before anything else is asked, every time.
            plug::power(card).is_on()?;
            let is_software = match self.is_software {
                Some(is) => is,
                None => *self.is_software.insert(card::is_software(card)?),
            };
            // Windows counts nothing of the processor in a card's guise, and nobody is shown it.
            let whole = match is_software {
                true => Whole::default(),
                false => card::whole(card)?,
            };
            Ok((is_software, whole))
        });
        // No card has 256 TB.
        let read =
            read.and_then(
                |(is_software, whole)| match (whole.dedicated | whole.shared) >> 48 {
                    0 => Ok((is_software, whole)),
                    _ => Err(Lack::Unreasonable),
                },
            );
        let (is_software, whole) = read.inspect_err(|_| {
            self.before = None;
            self.seen.clear();
        })?;
        if is_software {
            return Ok(Load::of_software());
        }
        let usage = busiest(self.before.as_ref(), &whole.engines, gap);
        self.before = Some(whole.engines);
        let mut before = std::mem::take(&mut self.seen);
        let mut of = HashMap::with_capacity(processes.len());
        for id in processes {
            let engines = match engines(card, id) {
                Ok(Some(engines)) => engines,
                // Another by now, or none at all.
                Ok(None) => continue,
                Err(lack) => {
                    of.insert(*id, Shown::Unavailable(lack));
                    continue;
                }
            };
            let used = match (before.remove(id), &engines) {
                (None, _) => Shown::Reading,
                // It had nothing to do with this card, and has not yet done anything.
                (_, None) => Shown::Value(0.),
                (Some(None), Some(_)) => Shown::Reading,
                (Some(old), Some(now)) => busiest(old.as_ref(), now, gap),
            };
            of.insert(*id, used);
            self.seen.insert(*id, engines);
        }
        Ok(Load {
            is_software: false,
            usage,
            dedicated: whole.dedicated,
            shared: whole.shared,
            processes: of,
        })
    }
}

/// What the process has used of the card. Nothing at all when it is gone.
fn engines(card: &Card, id: &Identity) -> Result<Option<Option<Engines>>, Lack> {
    let process = match Process::open(id.pid, Rights::Cards) {
        Ok(process) => process,
        Err(NotOpen::Gone) => return Ok(None),
        Err(NotOpen::Lack(lack)) => return Err(lack),
    };
    if Some(process.created()?) != id.created {
        return Ok(None);
    }
    card::of_process(card, &process).map(Some)
}

/// The share of the engine that worked most. If one of them cannot be known, that one could be it.
fn busiest(before: Option<&Engines>, now: &Engines, gap: Duration) -> Shown<f64> {
    let Some(before) = before.filter(|b| b.len() == now.len()) else {
        return Shown::Reading;
    };
    let mut most = Shown::Value(0_f64);
    for ((old, then), (new, at)) in before.iter().zip(now) {
        let one = match at.since(then, gap) {
            Some(span) => share(*old, *new, span),
            None => Shown::Reading,
        };
        most = most.and_then(|most| one.map(|one| one.max(most)));
    }
    most
}

/// What a process has used of the cards, and what is not known of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Used {
    /// The share of the busiest engine of all, and the card that has it, by its place in the list.
    pub most: Shown<(f64, usize)>,
    /// How many cards are not counted in it.
    pub missing: usize,
}

/// `each`: what it has used of each card.
pub fn used(each: impl IntoIterator<Item = Shown<f64>>) -> Used {
    let (mut most, mut missing, mut why, mut reading) = (None, 0, None, false);
    for (n, one) in each.into_iter().enumerate() {
        match one {
            Shown::Value(share) => {
                if most.is_none_or(|(old, _)| share > old) {
                    most = Some((share, n));
                }
            }
            Shown::Reading => {
                reading = true;
                missing += 1;
            }
            Shown::Unavailable(lack) => {
                missing += 1;
                why = Some(why.map_or(lack, |old| if old == lack { lack } else { Lack::Unknown }));
            }
        }
    }
    let most = match most {
        Some(most) => Shown::Value(most),
        None if reading => Shown::Reading,
        None => Shown::Unavailable(why.unwrap_or(Lack::NotProvided)),
    };
    Used { most, missing }
}

#[cfg(feature = "trial")]
impl super::Counters for (bool, Whole) {
    fn counters(&mut self) -> Vec<&mut u64> {
        let Whole {
            engines,
            dedicated,
            shared,
        } = &mut self.1;
        let times = engines.iter_mut().map(|(time, _)| time);
        times.chain([dedicated, shared]).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::rate::tests::{Clock, GAP};
    use super::*;

    #[test]
    fn a_card_is_as_busy_as_its_busiest_engine() {
        let clock = Clock::start();
        let at =
            |at, times: &[u64]| -> Engines { times.iter().map(|t| (*t, clock.at(at))).collect() };
        let first = at(0, &[0, 0, 0]);
        assert_eq!(busiest(None, &first, GAP), Shown::Reading);
        let then = at(1000, &[3_000_000, 6_000_000, 0]);
        assert_eq!(busiest(Some(&first), &then, GAP), Shown::Value(0.6));
        assert_eq!(
            busiest(Some(&then), &at(2000, &[3_000_000, 6_000_000, 0]), GAP),
            Shown::Value(0.)
        );
        // Reset by its driver, and more than there is time.
        for odd in [[0, 0, 0], [15_000_000, 6_000_000, 0]] {
            let odd = busiest(Some(&then), &at(2000, &odd), GAP);
            assert_eq!(odd, Shown::Unavailable(Lack::Unreasonable));
        }
        assert_eq!(busiest(Some(&then), &at(2000, &[0]), GAP), Shown::Reading);
        assert_eq!(
            busiest(Some(&first), &at(9000, &[1, 1, 1]), GAP),
            Shown::Reading
        );
    }

    #[test]
    fn a_process_counts_on_the_cards_that_can_be_asked() {
        let asleep = Shown::Unavailable(Lack::Asleep);
        let of = |each: &[Shown<f64>]| {
            let of = used(each.iter().copied());
            (of.most, of.missing)
        };
        assert_eq!(
            of(&[Shown::Value(0.1), Shown::Value(0.4)]),
            (Shown::Value((0.4, 1)), 0)
        );
        assert_eq!(of(&[asleep, Shown::Value(0.)]), (Shown::Value((0., 1)), 1));
        assert_eq!(of(&[asleep, asleep]), (Shown::Unavailable(Lack::Asleep), 2));
        assert_eq!(of(&[asleep, Shown::Reading]), (Shown::Reading, 2));
        let unknown = Shown::Unavailable(Lack::SleepUnknown);
        assert_eq!(
            of(&[asleep, unknown]),
            (Shown::Unavailable(Lack::Unknown), 2)
        );
        assert_eq!(of(&[]), (Shown::Unavailable(Lack::NotProvided), 0));
    }

    #[test]
    fn this_computers_cards_are_read() {
        let list = super::super::processes::Reader::default()
            .read(GAP)
            .unwrap();
        let ids: Vec<_> = list.all.iter().map(|p| p.id).collect();
        for card in plug::cards().unwrap() {
            let mut reader = CardReader::default();
            let first = match reader.read(&card, &ids, GAP) {
                Ok(first) => first,
                Err(lack) => {
                    // Its power may be another from one moment to the next.
                    if [Lack::Asleep, Lack::SleepUnknown].contains(&lack) {
                        continue;
                    }
                    // Windows itself says nothing of it, as of the one a virtual computer has.
                    let asked = plug::power(&card).is_on();
                    let asked = asked.and_then(|()| card::is_software(&card));
                    let asked = asked.and_then(|_| card::whole(&card));
                    assert!([Some(lack), Some(Lack::Asleep)].contains(&asked.err()));
                    continue;
                }
            };
            if first.is_software {
                continue;
            }
            assert_eq!(first.usage, Shown::Reading);
            std::thread::sleep(Duration::from_millis(200));
            // It may have gone to sleep.
            if let Ok(then) = reader.read(&card, &ids, GAP) {
                assert_ne!(then.usage, Shown::Reading);
                assert!(then.processes.values().any(|u| u.value().is_some()));
            }
        }
    }
}
