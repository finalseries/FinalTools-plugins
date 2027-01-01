//! What the graphics cards do, and which process has them do it (SM-REQ-318, 319, 332).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::identity::Identity;
use super::lately::Lately;
use super::rate::{share, Taken};
use super::sys::card::{self, About, Engine, Engines, Kind, Own, Sensors, Whole};
use super::sys::plug::{self, Card};
use super::sys::process::{NotOpen, Process, Rights};
use crate::source::{Lack, Shown};

#[derive(Clone, Debug, PartialEq)]
pub struct Load {
    /// Only the processor, acting as a card: it is not listed.
    pub is_software: bool,
    pub about: Arc<About>,
    /// Of the busiest engine, from 0 to 1.
    pub usage: Shown<f64>,
    /// The same of those that are for one thing, in the order of [`Engine`]. A card has not all of them.
    pub engines: Vec<(Engine, Shown<f64>)>,
    /// In bytes.
    pub dedicated: u64,
    pub shared: u64,
    pub sensors: Shown<Sensors>,
    pub processes: HashMap<Identity, Had>,
}

/// What one process has of a card.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Had {
    /// The share of the engine it has the most of, and what that is for.
    pub usage: Shown<(f64, Engine)>,
    /// In bytes.
    pub dedicated: Shown<u64>,
    pub shared: Shown<u64>,
}

impl Had {
    pub const READING: Had = Had {
        usage: Shown::Reading,
        dedicated: Shown::Reading,
        shared: Shown::Reading,
    };

    pub const NONE: Had = Had {
        usage: Shown::Value((0., Engine::Draw)),
        dedicated: Shown::Value(0),
        shared: Shown::Value(0),
    };

    pub fn lacking(lack: Lack) -> Had {
        Had {
            usage: Shown::Unavailable(lack),
            dedicated: Shown::Unavailable(lack),
            shared: Shown::Unavailable(lack),
        }
    }
}

impl Load {
    fn of_software() -> Load {
        Load {
            is_software: true,
            about: Arc::new(unsaid(0)),
            usage: Shown::Unavailable(Lack::NotProvided),
            engines: Vec::new(),
            dedicated: 0,
            shared: 0,
            sensors: Shown::Unavailable(Lack::NotProvided),
            processes: HashMap::new(),
        }
    }
}

/// What is known of a card that says nothing of itself.
fn unsaid(engines: usize) -> About {
    About {
        kind: Kind::Unsaid,
        engines: vec![Engine::Other; engines],
        dedicated: None,
        shared: None,
    }
}

#[derive(Default)]
pub struct CardReader {
    /// Only what the card does, and nothing its driver would have to be asked for.
    is_brief: bool,
    is_software: Option<bool>,
    about: Option<Arc<About>>,
    before: Option<Engines>,
    lately: Lately,
    seen: HashMap<Identity, Option<Own>>,
}

impl CardReader {
    /// For whoever only wants its usage.
    pub fn brief() -> CardReader {
        CardReader {
            is_brief: true,
            ..Default::default()
        }
    }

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
            self.lately.forget();
        })?;
        if is_software {
            return Ok(Load::of_software());
        }
        let about = self.about(card, whole.engines.len());
        let sensors = self.sensors(card, &about, &whole.engines);
        let shares = shares(self.before.as_ref(), &whole.engines, gap);
        self.before = Some(whole.engines);
        let mut before = std::mem::take(&mut self.seen);
        let mut of = HashMap::with_capacity(processes.len());
        for id in processes {
            let own = match own(card, &whole.borrowed, id) {
                Ok(Some(own)) => own,
                // Another by now, or none at all.
                Ok(None) => continue,
                Err(lack) => {
                    of.insert(*id, Had::lacking(lack));
                    continue;
                }
            };
            of.insert(*id, had(before.remove(id), own.as_ref(), &about, gap));
            self.seen.insert(*id, own);
        }
        Ok(Load {
            is_software: false,
            usage: busiest(&shares, &about.engines).map(|(share, _)| share),
            engines: by_kind(&shares, &about.engines),
            about,
            dedicated: whole.dedicated,
            shared: whole.shared,
            sensors,
            processes: of,
        })
    }

    /// Asked once. If it is refused, or the driver has other engines by now, it is asked again.
    fn about(&mut self, card: &Card, engines: usize) -> Arc<About> {
        self.about = self.about.take().filter(|a| a.engines.len() == engines);
        if self.about.is_none() && !self.is_brief {
            let about = card::about(card).ok();
            let about = about.filter(|a| a.engines.len() == engines);
            self.about = about.map(Arc::new);
        }
        let about = self.about.clone();
        about.unwrap_or_else(|| Arc::new(unsaid(engines)))
    }

    fn sensors(&mut self, card: &Card, about: &About, engines: &Engines) -> Shown<Sensors> {
        if self.is_brief {
            return Shown::Unavailable(Lack::NotProvided);
        }
        let times = engines.iter().map(|(time, _)| *time);
        let count = times.fold(0, u64::wrapping_add);
        let is_used = self.lately.look(count, Instant::now());
        is_used.and_then(|()| card::sensors(card, about).into())
    }
}

/// What the process has of the card. Nothing at all when it is gone.
fn own(card: &Card, borrowed: &[bool], id: &Identity) -> Result<Option<Option<Own>>, Lack> {
    let process = match Process::open(id.pid, Rights::Cards) {
        Ok(process) => process,
        Err(NotOpen::Gone) => return Ok(None),
        Err(NotOpen::Lack(lack)) => return Err(lack),
    };
    if Some(process.created()?) != id.created {
        return Ok(None);
    }
    card::of_process(card, borrowed, &process).map(Some)
}

/// `before` is None when it was not asked about then.
fn had(before: Option<Option<Own>>, now: Option<&Own>, about: &About, gap: Duration) -> Had {
    let Some(now) = now else {
        // It has nothing to do with this card, and if that is so for the first time it may have had until now.
        return match before {
            Some(_) => Had::NONE,
            None => Had {
                usage: Shown::Reading,
                ..Had::NONE
            },
        };
    };
    let at = |own: &Own| -> Engines { own.engines.iter().map(|t| (*t, own.taken)).collect() };
    let shares = shares(before.flatten().as_ref().map(at).as_ref(), &at(now), gap);
    Had {
        usage: busiest(&shares, &about.engines),
        dedicated: now.memory.map(|(dedicated, _)| dedicated).into(),
        shared: now.memory.map(|(_, shared)| shared).into(),
    }
}

/// Of each engine, how much of the time it has worked.
fn shares(before: Option<&Engines>, now: &Engines, gap: Duration) -> Vec<Shown<f64>> {
    let Some(before) = before.filter(|b| b.len() == now.len()) else {
        return vec![Shown::Reading; now.len()];
    };
    let one = |((old, then), (new, at)): (&(u64, Taken), &(u64, Taken))| match at.since(then, gap) {
        Some(span) => share(*old, *new, span),
        None => Shown::Reading,
    };
    before.iter().zip(now).map(one).collect()
}

/// The share of the engine that worked most, and what that is for. If one of them cannot be known, that one could be it.
fn busiest(shares: &[Shown<f64>], engines: &[Engine]) -> Shown<(f64, Engine)> {
    let kinds = engines
        .iter()
        .copied()
        .chain(std::iter::repeat(Engine::Other));
    let mut most = Shown::Value((0_f64, engines.first().copied().unwrap_or(Engine::Other)));
    for (one, kind) in shares.iter().zip(kinds) {
        most = most.and_then(|most| one.map(|one| if one > most.0 { (one, kind) } else { most }));
    }
    most
}

fn by_kind(shares: &[Shown<f64>], engines: &[Engine]) -> Vec<(Engine, Shown<f64>)> {
    let mut kinds = engines.to_vec();
    kinds.sort_unstable();
    kinds.dedup();
    let of = |kind: Engine| {
        let own = shares.iter().zip(engines).filter(|(_, e)| **e == kind);
        let own: Vec<_> = own.map(|(share, _)| *share).collect();
        (kind, busiest(&own, &[]).map(|(share, _)| share))
    };
    kinds.into_iter().map(of).collect()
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
            borrowed: _,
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
        let busiest = |before, now: &Engines| {
            let of = busiest(&shares(before, now, GAP), &[Engine::Draw]);
            of.map(|(share, _)| share)
        };
        assert_eq!(busiest(None, &first), Shown::Reading);
        let then = at(1000, &[3_000_000, 6_000_000, 0]);
        assert_eq!(busiest(Some(&first), &then), Shown::Value(0.6));
        assert_eq!(
            busiest(Some(&then), &at(2000, &[3_000_000, 6_000_000, 0])),
            Shown::Value(0.)
        );
        // Reset by its driver, and more than there is time.
        for odd in [[0, 0, 0], [15_000_000, 6_000_000, 0]] {
            let odd = busiest(Some(&then), &at(2000, &odd));
            assert_eq!(odd, Shown::Unavailable(Lack::Unreasonable));
        }
        assert_eq!(busiest(Some(&then), &at(2000, &[0])), Shown::Reading);
        assert_eq!(busiest(Some(&first), &at(9000, &[1, 1, 1])), Shown::Reading);
    }

    #[test]
    fn each_kind_of_engine_is_as_busy_as_its_busiest() {
        let of = [0.1, 0.7, 0.4, 0.].map(Shown::Value);
        let kinds = [Engine::Copy, Engine::Draw, Engine::Copy, Engine::Decode];
        assert_eq!(busiest(&of, &kinds), Shown::Value((0.7, Engine::Draw)));
        let each = [
            (Engine::Draw, Shown::Value(0.7)),
            (Engine::Copy, Shown::Value(0.4)),
            (Engine::Decode, Shown::Value(0.)),
        ];
        assert_eq!(by_kind(&of, &kinds), each);
    }

    #[test]
    fn a_process_has_nothing_of_a_card_it_never_used() {
        let (clock, about) = (Clock::start(), unsaid(1));
        let own = |at, time| Own {
            engines: vec![time],
            taken: clock.at(at),
            memory: Ok((7, 3)),
        };
        assert_eq!(had(Some(None), None, &about, GAP), Had::NONE);
        assert_eq!(had(None, None, &about, GAP).usage, Shown::Reading);
        // It began to use it: how much is known the next time.
        let first = had(Some(None), Some(&own(0, 0)), &about, GAP);
        assert_eq!(
            (first.usage, first.dedicated),
            (Shown::Reading, Shown::Value(7))
        );
        let then = had(
            Some(Some(own(0, 0))),
            Some(&own(1000, 5_000_000)),
            &about,
            GAP,
        );
        assert_eq!(then.usage, Shown::Value((0.5, Engine::Other)));
        // What it did is known also where its memory is not.
        let less = Own {
            memory: Err(Lack::Unknown),
            ..own(1000, 5_000_000)
        };
        let then = had(Some(Some(own(0, 0))), Some(&less), &about, GAP);
        assert_eq!(then.usage, Shown::Value((0.5, Engine::Other)));
        let lack = Shown::Unavailable(Lack::Unknown);
        assert_eq!((then.dedicated, then.shared), (lack, lack));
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
                let each = || then.processes.values();
                assert!(each().any(|h| h.usage.value().is_some()));
                assert!(each().any(|h| h.dedicated.value().is_some()));
                assert!(!then.engines.is_empty());
            }
        }
    }
}
