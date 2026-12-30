//! The media keys: while the music is this computer's, Windows knows of it ([`crate::smtc`]), and gives the keys to this
//! program. Music that a Roon Server plays elsewhere is left out unless the person wants it: who pauses a film on this computer
//! does not mean the living room.

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::kept::Source;
use crate::player::Player;
use crate::rest::STOPPED;
use crate::smtc::{Controls, Key, Shown, Status};
use crate::zones::{State, Zone};
use crate::{here, lock};

/// What the keys could be for.
#[derive(Debug, PartialEq)]
enum Seen<'a> {
    /// No zone, or no server just now.
    Nothing,
    /// Music that is not for the keys of this computer.
    Elsewhere,
    Here(&'a Zone, Status),
}

fn seen(player: &Player) -> Seen<'_> {
    let Some(zone) = player.live() else {
        return Seen::Nothing;
    };
    // By its name, which is all a server tells of it. Who calls it something else in Roon can still switch it on for all.
    let speaker = || {
        let name = here::name();
        player.here().is_some() && zone.outputs.iter().any(|o| o.name == name)
    };
    if player.source() != Source::YouTube && !player.look().afar && !speaker() {
        return Seen::Elsewhere;
    }
    let status = match zone.state {
        _ if zone.playing.is_none() => Status::Stopped,
        State::Playing | State::Loading => Status::Playing,
        State::Paused => Status::Paused,
        State::Stopped => Status::Stopped,
    };
    Seen::Here(zone, status)
}

fn shown(zone: &Zone, status: Status) -> Shown {
    let lines = zone.playing.as_ref().map(|p| p.lines.clone());
    let lines = lines.unwrap_or_default();
    Shown {
        status,
        title: lines.line1.unwrap_or_default(),
        artist: lines.line2.unwrap_or_default(),
        album: lines.line3.unwrap_or_default(),
        main: zone.main().is_some(),
        previous: zone.previous,
        next: zone.next,
    }
}

/// The zone the keys are for. It has them once it played, and keeps them while it is paused.
#[derive(Default)]
struct Hold {
    zone: Option<String>,
    stopped: Option<Instant>,
}

impl Hold {
    /// Whether it has them as things are at `at`; and how long it still has, when it does not play any more.
    fn has(&mut self, seen: &Seen, at: Instant) -> (bool, Option<Duration>) {
        let same = |zone: &Zone| self.zone.as_ref() == Some(&zone.id);
        match seen {
            Seen::Here(zone, Status::Playing) => {
                *self = Hold {
                    zone: Some(zone.id.clone()),
                    stopped: None,
                };
            }
            Seen::Here(zone, Status::Paused) if same(zone) => self.stopped = None,
            // The next song may take a moment, and the server may be back in one.
            Seen::Nothing if self.zone.is_some() => {
                self.stopped.get_or_insert(at);
            }
            Seen::Here(zone, Status::Stopped) if same(zone) => {
                self.stopped.get_or_insert(at);
            }
            _ => *self = Hold::default(),
        }
        let left = self
            .stopped
            .map(|since| STOPPED.saturating_sub(at.saturating_duration_since(since)));
        if left == Some(Duration::ZERO) {
            *self = Hold::default();
        }
        (self.zone.is_some(), left.filter(|l| !l.is_zero()))
    }
}

/// What the server calls that which a key is for. None when it cannot be done now, or is so already.
pub(crate) fn called(zone: &Zone, key: Key) -> Option<&'static str> {
    Some(match (key, zone.main()) {
        (Key::Play, Some("play")) => "play",
        // A stream can only be stopped.
        (Key::Pause, Some(what @ ("pause" | "stop"))) => what,
        (Key::Previous, _) if zone.previous => "previous",
        (Key::Next, _) if zone.next => "next",
        _ => return None,
    })
}

/// A key was pressed. What it is for may have changed on the way here.
fn press(player: &Player, key: Key) {
    let Seen::Here(zone, _) = seen(player) else {
        return;
    };
    if let Some(what) = called(zone, key) {
        player.control(what);
    }
}

/// Tells Windows what `player` has, each time it `rings`, until it is closed.
pub fn follow(player: Arc<Mutex<Player>>, rings: Receiver<()>) {
    std::thread::spawn(move || {
        let (mut hold, mut controls) = (Hold::default(), None::<Controls>);
        loop {
            let (now, left) = {
                let player = lock(&player);
                if player.is_closed() {
                    return;
                }
                let seen = seen(&player);
                let (has, left) = hold.has(&seen, Instant::now());
                let now = match seen {
                    Seen::Here(zone, status) => Some((shown(zone, status), player.cover())),
                    _ => None,
                };
                (has.then_some(now), left)
            };
            // Not with the player locked: Windows may be giving it a key.
            match now {
                None => controls = None,
                // It is not known what is next.
                Some(None) => {}
                Some(Some((shown, cover))) => {
                    if controls.is_none() {
                        let own = player.clone();
                        controls = Controls::new(move |key| press(&lock(&own), key)).ok();
                    }
                    let told = controls.as_mut().map(|c| c.show(shown, cover));
                    if !matches!(told, Some(Ok(()))) {
                        // A Windows without them. It would be no different the next time.
                        return;
                    }
                }
            }
            let rung = match left {
                Some(left) => rings.recv_timeout(left),
                None => rings.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match rung {
                Err(RecvTimeoutError::Disconnected) => return,
                _ => while rings.try_recv().is_ok() {},
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::zone;
    use crate::here::Standing;
    use crate::kept::Look;
    use crate::link::{Input, News, Order};
    use crate::zones::Zones;
    use serde_json::{json, Value};
    use std::sync::mpsc::channel;

    fn player() -> (Player, Receiver<Input>) {
        let (tx, orders) = channel();
        let mut player = Player::new(tx, Arc::new(|| ()));
        player.choose(Some("o1".into()));
        (player, orders)
    }

    fn tell(player: &mut Player, zones: Value) {
        let mut all = Zones::default();
        all.hear("Subscribed", &json!({"zones": zones}));
        player.news(News::Zones(all));
    }

    fn youtube() -> (Player, Receiver<Input>) {
        let (mut player, orders) = player();
        player.from(Source::YouTube);
        (player, orders)
    }

    fn controls(orders: &Receiver<Input>) -> Vec<&'static str> {
        let what = |input| match input {
            Input::Order(Order::Control { what, .. }) => Some(what),
            _ => None,
        };
        orders.try_iter().filter_map(what).collect()
    }

    #[test]
    fn music_elsewhere_is_left_out_until_the_person_wants_it() {
        let (mut player, orders) = player();
        assert_eq!(seen(&player), Seen::Nothing);
        tell(&mut player, json!([zone(1, "playing", "歌", 30)]));
        assert_eq!(seen(&player), Seen::Elsewhere);
        press(&player, Key::Pause);
        assert_eq!(controls(&orders), [""; 0]);
        player.set_look(Look {
            afar: true,
            ..Look::default()
        });
        assert!(matches!(seen(&player), Seen::Here(_, Status::Playing)));
        press(&player, Key::Pause);
        assert_eq!(controls(&orders), ["pause"]);
    }

    #[test]
    fn this_computer_as_a_speaker_is_not_elsewhere() {
        let (mut player, _orders) = player();
        let mut own = zone(1, "playing", "歌", 30);
        own["outputs"][0]["display_name"] = json!(here::name());
        tell(
            &mut player,
            json!([own.clone(), zone(2, "playing", "歌", 1)]),
        );
        assert_eq!(seen(&player), Seen::Elsewhere, "it is another program's");
        player.news(News::Here(Some(Standing::On)));
        assert!(matches!(seen(&player), Seen::Here(..)));
        // Together with others it is heard here as well.
        let other = zone(3, "playing", "歌", 1)["outputs"][0].clone();
        own["outputs"].as_array_mut().unwrap().insert(0, other);
        tell(&mut player, json!([own, zone(2, "playing", "歌", 1)]));
        assert!(matches!(seen(&player), Seen::Here(..)));
        player.choose_zone("z2");
        assert_eq!(seen(&player), Seen::Elsewhere);
    }

    #[test]
    fn a_key_does_what_can_be_done_and_not_the_opposite() {
        let (mut player, orders) = youtube();
        let mut all = |zone: Value| {
            tell(&mut player, json!([zone]));
            for key in [Key::Play, Key::Pause, Key::Previous, Key::Next] {
                press(&player, key);
            }
            controls(&orders)
        };
        let with = |state: &str, more: [bool; 4]| {
            let mut zone = zone(1, state, "歌", 30);
            let names = ["play", "pause", "previous", "next"];
            for (name, may) in names.into_iter().zip(more) {
                zone[format!("is_{name}_allowed")] = json!(may);
            }
            zone
        };
        let playing = with("playing", [false, true, true, true]);
        assert_eq!(all(playing), ["pause", "previous", "next"]);
        assert_eq!(
            all(with("paused", [true, false, false, true])),
            ["play", "next"]
        );
        assert_eq!(all(with("playing", [false; 4])), ["stop"]);
        assert_eq!(all(with("stopped", [false; 4])), [""; 0]);
    }

    #[test]
    fn it_has_the_keys_from_when_it_plays_until_it_is_over() {
        let start = Instant::now();
        let at = |n| start + Duration::from_secs(n);
        let secs = |n| Some(Duration::from_secs(n));
        let (mut player, _orders) = youtube();
        let mut hold = Hold::default();
        let mut has = |zone: Option<(u32, &str)>, n| {
            match zone {
                Some((which, state)) => {
                    player.choose(Some(format!("o{which}")));
                    tell(&mut player, json!([self::zone(which, state, "歌", 30)]));
                }
                None => player.news(News::Lost),
            }
            hold.has(&seen(&player), at(n))
        };
        // Paused since before: another program may have them.
        assert_eq!(has(Some((1, "paused")), 0), (false, None));
        assert_eq!(has(None, 1), (false, None));
        assert_eq!(has(Some((1, "playing")), 2), (true, None));
        assert_eq!(has(Some((1, "paused")), 3), (true, None));
        // However long that is.
        assert_eq!(has(Some((1, "paused")), 9000), (true, None));
        // The next song, and a server that is back at once.
        assert_eq!(has(Some((1, "stopped")), 9001), (true, secs(5)));
        assert_eq!(has(None, 9003), (true, secs(3)));
        assert_eq!(has(Some((1, "loading")), 9004), (true, None));
        assert_eq!(has(Some((1, "stopped")), 9005), (true, secs(5)));
        assert_eq!(has(Some((1, "stopped")), 9010), (false, None));
        assert_eq!(has(Some((1, "paused")), 9011), (false, None));
        // Another zone has them when it plays.
        assert_eq!(has(Some((1, "playing")), 9012), (true, None));
        assert_eq!(has(Some((2, "paused")), 9013), (false, None));
        // Nor does it wait where they are not for it any more.
        assert_eq!(has(Some((2, "playing")), 9014), (true, None));
        assert_eq!(hold.has(&Seen::Elsewhere, at(9015)), (false, None));
    }

    /// Presses the real keys. Nothing else may be playing, or they would be for that.
    #[test]
    #[ignore = "presses the media keys of this computer"]
    fn windows_gives_the_keys_to_what_plays() {
        use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager as Manager;
        let (mut player, orders) = youtube();
        player.want_covers();
        let player = Arc::new(Mutex::new(player));
        let (ring, rings) = channel();
        follow(player.clone(), rings);
        let all = Manager::RequestAsync().unwrap().join().unwrap();
        let wait = || std::thread::sleep(Duration::from_millis(900));
        // The program that has the keys now, and the song it has.
        let current = || {
            let session = all.GetCurrentSession().ok()?;
            let of = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
            let own = std::env::current_exe().unwrap();
            let own = own.file_name().unwrap().to_str().unwrap();
            let is = session.SourceAppUserModelId().ok()?.to_string_lossy() == own;
            is.then(|| {
                (
                    of.Title().unwrap().to_string_lossy(),
                    of.Thumbnail().is_ok(),
                )
            })
        };
        let plays = |state: &str| {
            let mut one = zone(1, state, "媒体键试验", 30);
            let playing = state == "playing";
            for (name, may) in [("play", !playing), ("pause", playing), ("next", true)] {
                one[format!("is_{name}_allowed")] = json!(may);
            }
            tell(&mut lock(&player), json!([one]));
            ring.send(()).unwrap();
            wait();
        };
        let press = |key| {
            assert!(current().is_some(), "the key would be another program's");
            crate::smtc::press(key);
            wait();
            controls(&orders)
        };
        assert_eq!(current(), None);
        plays("playing");
        assert_eq!(current(), Some(("媒体键试验".into(), false)));
        // Its cover comes later.
        let asked = orders.try_iter().find_map(|input| match input {
            Input::Order(Order::Picture { key, side, ask }) => Some((key, side, ask)),
            _ => None,
        });
        let (key, side, ask) = asked.unwrap();
        lock(&player).news(News::Picture {
            key,
            side,
            ask,
            picture: Some(include_bytes!("../../../testdata/photo.jpg").to_vec()),
        });
        ring.send(()).unwrap();
        wait();
        assert_eq!(current(), Some(("媒体键试验".into(), true)));
        assert_eq!(press(0xB3), ["pause"]);
        plays("paused");
        assert_eq!(press(0xB3), ["play"]);
        assert_eq!(press(0xB0), ["next"]);
        lock(&player).close();
        ring.send(()).unwrap();
        wait();
        assert_eq!(current(), None);
    }
}
