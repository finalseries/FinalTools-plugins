//! The volumes on their way to the server. A press counts from the last of them, so that presses in a row go on from each
//! other; answers and reports of the volume come in any order, and some reports not at all.

use std::time::{Duration, Instant};

use crate::zones::near;

/// A request this old no longer counts, whatever became of it: the next press goes on from what is shown.
const OLD: Duration = Duration::from_secs(5);

#[derive(Clone, Default)]
pub struct Aims {
    /// The oldest first.
    sent: Vec<Aim>,
    asks: u64,
}

#[derive(Clone)]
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
        self.latest(output)
    }

    fn latest(&self, output: &str) -> Option<f64> {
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

    /// The server tells another volume than before.
    pub fn told(&mut self, output: &str, now: Option<f64>) {
        // One that is reached is over, and so are those before it. Of two that lead there it is the first: with the
        // second taken for it, those between them would be forgotten.
        let reached = |a: &&Aim| a.output == output && now.is_some_and(|v| near(v, a.to));
        let reached = self.sent.iter().find(reached).map(|a| a.ask);
        self.sent.retain_mut(|a| {
            if a.output != output {
                return true;
            }
            // Somebody else's volume: only what the server has yet to do still counts.
            a.passed = reached.is_none();
            match reached {
                Some(ask) => a.ask > ask,
                None => !a.done,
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
        aims.told("o", Some(21.0));
        assert_eq!(aims.last("o"), Some(22.0));
        aims.told("o", Some(22.0));
        assert_eq!(aims.last("o"), None);
        // Both reports first, the numbers not quite the same.
        let mut aims = sent(&[21.1, 22.2]);
        aims.told("o", Some(21.1 + 1e-9));
        assert_eq!(aims.last("o"), Some(22.2));
        aims.told("o", Some(22.2));
        assert_eq!(aims.last("o"), None);
        aims.answered(1, true);
        aims.answered(2, true);
        assert_eq!(aims.last("o"), None);
        // One report for both.
        let mut aims = sent(&[21.0, 22.0]);
        aims.told("o", Some(22.0));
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
        aims.told("o", Some(5.0));
        assert_eq!(aims.last("o"), None);
        // Told before the answer, which then leaves nothing behind.
        let mut aims = sent(&[21.0]);
        aims.told("o", Some(5.0));
        assert_eq!(aims.last("o"), Some(21.0));
        aims.answered(1, true);
        assert_eq!(aims.last("o"), None);
    }

    /// A server that does what it was asked in turn, and whose answers and reports are on their way for any time. A
    /// report tells the volume of now, so it may stand for several.
    #[derive(Clone)]
    struct Server {
        aims: Aims,
        asked: Vec<f64>,
        done: usize,
        answered: usize,
        value: f64,
        shown: f64,
        elsewhere: bool,
    }

    impl Server {
        fn next(&self) -> f64 {
            self.aims.latest("o").unwrap_or(self.shown)
        }

        /// Everything that can happen from here, in every order.
        fn walk(&self, ends: &mut usize) {
            let quiet = self.answered == self.asked.len() && self.shown == self.value;
            if quiet {
                assert_eq!(self.next(), self.value, "{:?}", self.asked);
            }
            if !self.elsewhere {
                assert_eq!(self.next(), *self.asked.last().unwrap_or(&20.0));
            }
            if self.asked.len() < 3 {
                for step in [1.0, -1.0] {
                    let mut then = self.clone();
                    let to = self.next() + step;
                    then.asked.push(to);
                    assert_eq!(then.aims.send("o", to), then.asked.len() as u64);
                    then.walk(ends);
                }
            } else if quiet {
                *ends += 1;
            }
            if self.done < self.asked.len() {
                let mut then = self.clone();
                then.value = self.asked[self.done];
                then.done += 1;
                then.walk(ends);
            }
            if self.answered < self.done {
                let mut then = self.clone();
                then.answered += 1;
                then.aims.answered(then.answered as u64, true);
                then.walk(ends);
            }
            if self.shown != self.value {
                let mut then = self.clone();
                then.shown = self.value;
                then.aims.told("o", Some(self.value));
                then.walk(ends);
            }
            if !self.elsewhere {
                let mut then = self.clone();
                (then.value, then.elsewhere) = (50.0, true);
                then.walk(ends);
            }
        }
    }

    #[test]
    fn in_every_order_a_press_goes_on_from_the_one_before() {
        let server = Server {
            aims: Aims::default(),
            asked: vec![],
            done: 0,
            answered: 0,
            value: 20.0,
            shown: 20.0,
            elsewhere: false,
        };
        let mut ends = 0;
        server.walk(&mut ends);
        assert!(ends > 1000, "{ends}");
    }

    #[test]
    fn after_a_volume_from_elsewhere_the_requests_count_again() {
        let mut aims = sent(&[21.0, 22.0]);
        aims.told("o", Some(5.0));
        aims.told("o", Some(21.0));
        aims.answered(1, true);
        aims.answered(2, true);
        assert_eq!(aims.last("o"), Some(22.0));
    }

    #[test]
    fn outputs_are_apart_and_old_requests_do_not_count() {
        let mut aims = sent(&[21.0]);
        aims.send("p", 7.0);
        aims.told("p", Some(7.0));
        assert_eq!((aims.last("o"), aims.last("p")), (Some(21.0), None));
        // Said yes to, and never done.
        aims.answered(1, true);
        aims.sent[0].at -= OLD;
        assert_eq!(aims.last("o"), None);
    }
}
