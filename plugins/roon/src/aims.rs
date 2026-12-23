//! The volumes on their way to the server. A press counts from the last of them, so that presses in a row go on from each
//! other; answers and reports of the volume come in any order, and some reports not at all.

use std::time::{Duration, Instant};

use crate::zones::near;

/// A request this old no longer counts, whatever became of it: the next press goes on from what is shown.
const OLD: Duration = Duration::from_secs(5);

#[derive(Default)]
pub struct Aims {
    /// The oldest first.
    sent: Vec<Aim>,
    asks: u64,
}

struct Aim {
    ask: u64,
    output: String,
    to: f64,
    at: Instant,
    /// The server said yes, and has not told the volume yet.
    done: bool,
    /// The server told a volume that is none of ours since this was sent.
    passed: bool,
}

impl Aims {
    /// The number of a new request, which its answer comes back with.
    pub fn send(&mut self, output: &str, to: f64) -> u64 {
        self.asks += 1;
        self.sent.push(Aim {
            ask: self.asks,
            output: output.into(),
            to,
            at: Instant::now(),
            done: false,
            passed: false,
        });
        self.asks
    }

    /// Where the last request leads. None when the volume that is shown is the one to count from.
    pub fn last(&mut self, output: &str) -> Option<f64> {
        self.sent.retain(|a| a.at.elapsed() < OLD);
        let mut of = self.sent.iter().rev().filter(|a| a.output == output);
        of.next().map(|a| a.to)
    }

    pub fn answered(&mut self, ask: u64, done: bool) {
        self.sent.retain_mut(|a| {
            if a.ask != ask {
                return true;
            }
            a.done = done;
            done && !a.passed
        });
    }

    /// The server tells another volume than `before`.
    pub fn told(&mut self, output: &str, before: Option<f64>, now: Option<f64>) {
        let is = |to: f64, value: Option<f64>| value.is_some_and(|v| near(v, to));
        let mut of = self.sent.iter().filter(|a| a.output == output);
        // Up and down again may be told as nothing at all.
        let settled =
            of.clone().all(|a| a.done) && of.clone().next_back().is_some_and(|a| is(a.to, before));
        // One that is reached is over, and so are those before it.
        let reached = of.find(|a| is(a.to, now)).map(|a| a.ask);
        self.sent.retain_mut(|a| {
            if a.output != output {
                return true;
            }
            match reached {
                _ if settled => false,
                Some(ask) => a.ask > ask,
                // Somebody else's: only what the server has yet to do still counts.
                None => {
                    a.passed = true;
                    !a.done
                }
            }
        });
    }

    pub fn clear(&mut self) {
        self.sent.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Requests from 20 to each of `to`.
    fn sent(to: &[f64]) -> Aims {
        let mut aims = Aims::default();
        for (i, to) in to.iter().enumerate() {
            assert_eq!(aims.send("o", *to), i as u64 + 1);
        }
        aims
    }

    #[test]
    fn a_report_ends_what_it_reaches_whichever_way_round_the_answers_come() {
        // Both answers first.
        let mut aims = sent(&[21.0, 22.0]);
        aims.answered(1, true);
        aims.answered(2, true);
        aims.told("o", Some(20.0), Some(21.0));
        assert_eq!(aims.last("o"), Some(22.0));
        aims.told("o", Some(21.0), Some(22.0));
        assert_eq!(aims.last("o"), None);
        // Both reports first, the numbers not quite the same.
        let mut aims = sent(&[21.1, 22.2]);
        aims.told("o", Some(20.0), Some(21.1 + 1e-9));
        assert_eq!(aims.last("o"), Some(22.2));
        aims.told("o", Some(21.1), Some(22.2));
        assert_eq!(aims.last("o"), None);
        aims.answered(1, true);
        aims.answered(2, true);
        assert_eq!(aims.last("o"), None);
        // One report for both.
        let mut aims = sent(&[21.0, 22.0]);
        aims.told("o", Some(20.0), Some(22.0));
        assert_eq!(aims.last("o"), None);
    }

    #[test]
    fn a_refusal_takes_back_only_its_own() {
        let mut aims = sent(&[21.0, 22.0]);
        aims.answered(1, false);
        assert_eq!(aims.last("o"), Some(22.0));
        aims.answered(2, false);
        assert_eq!(aims.last("o"), None);
        let mut aims = sent(&[21.0, 22.0]);
        aims.answered(2, false);
        assert_eq!(aims.last("o"), Some(21.0));
    }

    #[test]
    fn a_volume_set_elsewhere_is_counted_from() {
        let mut aims = sent(&[21.0]);
        aims.answered(1, true);
        aims.told("o", Some(20.0), Some(5.0));
        assert_eq!(aims.last("o"), None);
        // Told before the answer, which then leaves nothing behind.
        let mut aims = sent(&[21.0]);
        aims.told("o", Some(20.0), Some(5.0));
        assert_eq!(aims.last("o"), Some(21.0));
        aims.answered(1, true);
        assert_eq!(aims.last("o"), None);
        // Up and down again without a word, and then to where the first one led.
        let mut aims = sent(&[21.0, 20.0]);
        aims.answered(1, true);
        aims.answered(2, true);
        aims.told("o", Some(20.0), Some(21.0));
        assert_eq!(aims.last("o"), None);
    }

    #[test]
    fn outputs_are_apart_and_old_requests_do_not_count() {
        let mut aims = sent(&[21.0]);
        aims.send("p", 7.0);
        aims.told("p", Some(6.0), Some(7.0));
        assert_eq!((aims.last("o"), aims.last("p")), (Some(21.0), None));
        // Said yes to, and never done.
        aims.answered(1, true);
        aims.sent[0].at -= OLD;
        assert_eq!(aims.last("o"), None);
    }
}
