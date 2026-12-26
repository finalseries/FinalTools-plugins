//! How long what played is still to be seen once it does not play any more: in the small window, and over FinalTools' input
//! box. Nobody is to have to put either away.

use std::time::{Duration, Instant};

use crate::player::Player;
use crate::zones::State;

/// After it stopped, or there is nothing that could go on, or no server. The next song may take a moment.
pub const STOPPED: Duration = Duration::from_secs(5);
/// While it is paused, it may go on with a press.
pub const PAUSED: Duration = Duration::from_secs(3 * 60);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Now {
    Plays,
    Paused,
    /// Also while there is nothing to play, or the server is not there.
    Stopped,
}

impl Now {
    pub fn of(player: &Player) -> Now {
        let zone = player.live().filter(|z| z.playing.is_some());
        match zone.map(|z| z.state) {
            Some(State::Playing | State::Loading) => Now::Plays,
            Some(State::Paused) => Now::Paused,
            Some(State::Stopped) | None => Now::Stopped,
        }
    }
}

/// Counts from when it does not play any more. Once the time is over it is over until something plays again.
#[derive(Default)]
pub struct Rest {
    /// There was something to be seen.
    begun: bool,
    /// Since when it does not play, and since when it is not even paused.
    quiet: Option<Instant>,
    stopped: Option<Instant>,
    over: bool,
}

impl Rest {
    /// For what is to be seen already, whether or not anything plays.
    pub fn begun() -> Rest {
        Rest {
            begun: true,
            ..Rest::default()
        }
    }

    /// How long it is still to be seen as things are at `at`, and nothing when that is over. None while it plays.
    pub fn left(&mut self, now: Now, at: Instant) -> Option<Duration> {
        if now == Now::Plays {
            *self = Rest::begun();
            return None;
        }
        if !self.begun && now == Now::Stopped {
            // Not known yet, or nothing that would have to go.
            return Some(Duration::ZERO);
        }
        self.begun = true;
        let gone = |since: Instant| at.saturating_duration_since(since);
        // Nobody may have asked in the moment it was over.
        self.over |= self.stopped.is_some_and(|since| gone(since) >= STOPPED);
        let mut left = PAUSED.saturating_sub(gone(*self.quiet.get_or_insert(at)));
        if now == Now::Stopped {
            let stopped = *self.stopped.get_or_insert(at);
            left = left.min(STOPPED.saturating_sub(gone(stopped)));
        } else {
            self.stopped = None;
        }
        self.over |= left.is_zero();
        Some(if self.over { Duration::ZERO } else { left })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::zone;
    use crate::link::News;
    use crate::zones::Zones;
    use serde_json::{json, Value};
    use std::sync::mpsc::channel;
    use std::sync::Arc;

    const NONE: Option<Duration> = Some(Duration::ZERO);

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn what_stopped_goes_soon_and_what_is_paused_later() {
        let start = Instant::now();
        let at = |n| start + secs(n);
        let mut rest = Rest::default();
        assert_eq!(rest.left(Now::Plays, at(0)), None);
        assert_eq!(rest.left(Now::Stopped, at(10)), Some(secs(5)));
        assert_eq!(rest.left(Now::Stopped, at(13)), Some(secs(2)));
        // The next song began.
        assert_eq!(rest.left(Now::Plays, at(14)), None);
        assert_eq!(rest.left(Now::Stopped, at(20)), Some(secs(5)));
        assert_eq!(rest.left(Now::Stopped, at(25)), NONE);
        assert_eq!(rest.left(Now::Plays, at(30)), None);
        assert_eq!(rest.left(Now::Paused, at(100)), Some(secs(180)));
        assert_eq!(rest.left(Now::Paused, at(279)), Some(secs(1)));
        assert_eq!(rest.left(Now::Paused, at(280)), NONE);
    }

    #[test]
    fn what_has_gone_comes_only_when_it_plays() {
        let start = Instant::now();
        let at = |n| start + secs(n);
        let mut rest = Rest::begun();
        assert_eq!(rest.left(Now::Stopped, at(0)), Some(secs(5)));
        assert_eq!(rest.left(Now::Stopped, at(6)), NONE);
        // The server is there again, and it is paused as before.
        assert_eq!(rest.left(Now::Paused, at(7)), NONE);
        assert_eq!(rest.left(Now::Plays, at(8)), None);
        assert_eq!(rest.left(Now::Paused, at(9)), Some(secs(180)));
        // Also when it is not asked for until after the time is over.
        assert_eq!(rest.left(Now::Stopped, at(20)), Some(secs(5)));
        assert_eq!(rest.left(Now::Paused, at(26)), NONE);
        assert_eq!(rest.left(Now::Plays, at(27)), None);
    }

    #[test]
    fn a_pause_counts_on_over_a_moment_without_the_server() {
        let start = Instant::now();
        let at = |n| start + secs(n);
        let mut rest = Rest::begun();
        assert_eq!(rest.left(Now::Paused, at(0)), Some(secs(180)));
        assert_eq!(rest.left(Now::Stopped, at(100)), Some(secs(5)));
        assert_eq!(rest.left(Now::Paused, at(103)), Some(secs(77)));
        // And the five seconds begin anew, but are no more than what is left of the three minutes.
        assert_eq!(rest.left(Now::Stopped, at(110)), Some(secs(5)));
        assert_eq!(rest.left(Now::Paused, at(112)), Some(secs(68)));
        assert_eq!(rest.left(Now::Stopped, at(178)), Some(secs(2)));
        assert_eq!(rest.left(Now::Stopped, at(180)), NONE);
    }

    #[test]
    fn a_song_that_is_paused_from_the_start_is_seen() {
        let start = Instant::now();
        let mut rest = Rest::default();
        // Until the server answers there is nothing, however long that takes.
        for n in [0, 60] {
            assert_eq!(rest.left(Now::Stopped, start + secs(n)), NONE);
        }
        let left = rest.left(Now::Paused, start + secs(61));
        assert_eq!(left, Some(secs(180)));
    }

    #[test]
    fn it_is_known_from_the_zone_whether_it_plays() {
        let (tx, _orders) = channel();
        let mut player = Player::new(tx, Arc::new(|| ()));
        player.choose(Some("o1".into()));
        assert_eq!(Now::of(&player), Now::Stopped);
        let mut tell = |state: &str, song: bool| {
            let mut one = zone(1, state, "歌", 30);
            if !song {
                one["now_playing"] = Value::Null;
            }
            let mut zones = Zones::default();
            zones.hear("Subscribed", &json!({"zones": [one]}));
            player.news(News::Zones(zones));
            Now::of(&player)
        };
        assert_eq!(tell("playing", true), Now::Plays);
        assert_eq!(tell("loading", true), Now::Plays);
        assert_eq!(tell("paused", true), Now::Paused);
        assert_eq!(tell("stopped", true), Now::Stopped);
        assert_eq!(tell("paused", false), Now::Stopped);
        assert_eq!(tell("playing", true), Now::Plays);
        player.news(News::Lost);
        assert_eq!(Now::of(&player), Now::Stopped);
    }
}
