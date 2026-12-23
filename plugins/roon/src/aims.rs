//! One volume at a time on its way to each output. Presses made meanwhile wait until the server tells the volume it
//! has now, and go on from there. With several on their way, a report could not be told from a volume set elsewhere.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

pub struct Aims {
    sent: BTreeMap<String, Aim>,
    asks: u64,
    /// How long to wait for a report. The server gives none when nothing changed, or when the output does not obey.
    patience: Duration,
}

struct Aim {
    ask: u64,
    at: Instant,
    /// The steps asked for since, up less down.
    more: i32,
}

impl Aims {
    pub fn new(patience: Duration) -> Aims {
        Aims {
            sent: BTreeMap::new(),
            asks: 0,
            patience,
        }
    }

    /// Whether this press is to be sent now. If not, it waits.
    pub fn press(&mut self, output: &str, up: bool) -> bool {
        match self.sent.get_mut(output) {
            Some(aim) if aim.at.elapsed() < self.patience => {
                aim.more += if up { 1 } else { -1 };
                false
            }
            _ => true,
        }
    }

    /// The number of a request that is sent, which its answer comes back with.
    pub fn sent(&mut self, output: &str) -> u64 {
        self.asks += 1;
        let (ask, at) = (self.asks, Instant::now());
        self.sent.insert(output.into(), Aim { ask, at, more: 0 });
        ask
    }

    /// The server tells another volume than before: the steps that waited for it.
    pub fn told(&mut self, output: &str) -> i32 {
        let aim = self.sent.remove(output);
        aim.filter(|a| a.at.elapsed() < self.patience)
            .map_or(0, |a| a.more)
    }

    /// What waited for it is given up with it.
    pub fn refused(&mut self, ask: u64) {
        self.sent.retain(|_, a| a.ask != ask);
    }

    pub fn clear(&mut self) {
        self.sent.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(3600);

    /// Presses, `true` for up, and what is on its way to the server and back.
    #[derive(Clone, Copy, Debug)]
    enum Step {
        Press(bool),
        Done,
        Told,
    }

    /// Plays the steps against a server at 20. None when one of them cannot be, else whether all is quiet at the end.
    fn play(steps: &[Step]) -> Option<bool> {
        let mut aims = Aims::new(LONG);
        let (mut value, mut shown, mut wanted) = (20, 20, 20);
        let mut way = None;
        for step in steps {
            match *step {
                Step::Press(up) => {
                    let by = if up { 1 } else { -1 };
                    wanted += by;
                    if aims.press("o", up) {
                        aims.sent("o");
                        assert_eq!(way.replace(shown + by), None);
                    }
                }
                Step::Done => value = way.take()?,
                Step::Told if shown == value => return None,
                Step::Told => {
                    shown = value;
                    let more = aims.told("o");
                    if more != 0 {
                        aims.sent("o");
                        assert_eq!(way.replace(shown + more), None);
                    }
                }
            }
        }
        let quiet = way.is_none() && shown == value;
        if quiet {
            assert_eq!(value, wanted, "{steps:?}");
        }
        Some(quiet)
    }

    #[test]
    fn no_press_is_lost_or_counted_twice_in_any_order() {
        let all = [
            Step::Press(true),
            Step::Press(false),
            Step::Done,
            Step::Told,
        ];
        let (mut paths, mut quiet) = (vec![vec![]], 0);
        for _ in 0..9 {
            let longer = paths.iter().flat_map(|p| {
                all.iter().map(move |s| {
                    let mut path: Vec<Step> = p.clone();
                    path.push(*s);
                    path
                })
            });
            paths = longer
                .filter(|p| {
                    let end = play(p);
                    quiet += u32::from(end == Some(true));
                    end.is_some()
                })
                .collect();
        }
        assert!(quiet > 100, "{quiet}");
    }

    #[test]
    fn what_never_comes_is_not_waited_for() {
        let mut aims = Aims::new(LONG);
        let ask = aims.sent("o");
        assert!(!aims.press("o", true));
        assert!(aims.press("p", true));
        // An answer to one before changes nothing.
        aims.refused(ask + 1);
        assert!(!aims.press("o", true));
        aims.refused(ask);
        assert!(aims.press("o", true));
        // No report in time: the next press is sent, and a late report brings none of those that waited.
        aims.sent("o");
        assert!(!aims.press("o", true));
        aims.patience = Duration::ZERO;
        assert!(aims.press("o", true));
        assert_eq!(aims.told("o"), 0);
    }
}
