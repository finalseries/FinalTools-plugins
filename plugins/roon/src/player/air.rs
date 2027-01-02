//! What plays is heard on the TV that shows it, unless the person wants only to see it. For Roon this computer has to play it,
//! which hands it on: then what plays is moved to this computer first, and back to where it was once the TV is not wanted any
//! more. When the TV went by itself it rests instead, and is not suddenly heard elsewhere.

use super::*;
use crate::cast::How;

/// How far it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) enum Air {
    #[default]
    No,
    /// YouTube is heard there.
    Tube,
    /// Roon: this computer is to become a speaker.
    Waits,
    /// What plays is moved here, with the transfer of this number, from the zone of this output.
    Comes(u64, String),
    /// It is played here, and was there before, if elsewhere. What was moved may not be seen here at once, nor that it left.
    Here { before: Option<String>, seen: bool },
    /// It is not played here, for this reason. It is not tried again by itself, only once this computer is chosen.
    Refused(Silent),
    /// It is moved back. With true since another zone was chosen: the TV still shows what plays, and is silent.
    Leaves(u64, bool),
}

/// Why what plays is only seen on the TV, or how it comes to be heard there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Silent {
    /// As the person wants it.
    Wanted,
    /// The page there is an old one.
    Page,
    /// It does not play it.
    Mute,
    /// YouTube is played by a browser, or by a TV's own YouTube.
    Compat,
    Linked,
    /// Roon does not play on this computer yet.
    Speaker,
    /// It did not move it here.
    Refused,
    /// The person chose another zone since, or this computer plays something else.
    Elsewhere,
}

fn has(zone: &Zone, output: &str) -> bool {
    zone.outputs.iter().any(|o| o.id == output)
}

impl Player {
    /// The way of the sound to the TV.
    pub fn far(&self) -> Arc<Far> {
        self.far.clone()
    }

    /// Why nothing is heard of a TV that shows what plays. None when it is.
    pub fn silent(&self) -> Option<Silent> {
        let tube = (self.source == Source::YouTube).then_some(&self.tube);
        Some(match &self.air {
            _ if self.look.tv_silent => Silent::Wanted,
            _ if !self.screens.sounds => Silent::Page,
            _ if tube.is_some_and(|t| t.tv.is_some()) => Silent::Linked,
            _ if tube.is_some_and(|t| t.compat) => Silent::Compat,
            Air::Waits | Air::Comes(..) => Silent::Speaker,
            Air::Refused(why) => *why,
            Air::Leaves(_, true) => Silent::Elsewhere,
            _ if self.screens.mute => Silent::Mute,
            _ => return None,
        })
    }

    /// This computer as Roon knows it: one of its outputs, and the zone that has it. By its name, which is all a server tells.
    fn own_speaker(&self) -> Option<(String, &Zone)> {
        let View::Zones(zones) = &self.view else {
            return None;
        };
        self.here?;
        let name = here::name();
        let own = |z: &Zone| {
            let output = z.outputs.iter().find(|o| o.name == name)?;
            Some(output.id.clone())
        };
        zones.all.iter().find_map(|z| Some((own(z)?, z)))
    }

    /// This computer plays something that is not of the zone that is chosen, where nothing is that could be moved here. That
    /// stays as it is.
    fn is_taken(&self) -> bool {
        let own = self.own_speaker().filter(|(_, z)| z.playing.is_some());
        let own = own.filter(|(_, z)| self.chosen.as_ref().is_none_or(|c| !has(z, c)));
        own.is_some() && self.live().is_none_or(|z| z.playing.is_none())
    }

    /// Another zone than this computer's is chosen.
    fn is_elsewhere(&self) -> bool {
        let (Some((_, own)), Some(zone)) = (self.own_speaker(), self.live()) else {
            return false;
        };
        own.id != zone.id
    }

    /// What plays was moved by the person, and there is nothing to be brought back.
    pub(super) fn moved_on(&mut self) {
        if let Air::Here { before, seen } = &mut self.air {
            (*before, *seen) = (None, false);
        }
    }

    fn air_to(&self, on: bool, hush: bool) {
        self.order(Order::Air { on, hush });
    }

    /// Whatever changed, what plays is to be heard where it should be.
    pub(super) fn settle_air(&mut self) {
        if self.closed {
            return;
        }
        let wanted = self.screens.is_heard() && !self.look.tv_silent;
        // It went by itself.
        let lost = matches!(self.screens.how, How::Not(_));
        if self.source == Source::External {
            if self.air != Air::No {
                self.air = Air::No;
                self.air_to(false, lost);
            }
            return;
        }
        if self.source == Source::YouTube {
            let on = wanted && !self.tube.compat && self.tube.tv.is_none();
            if on != (self.air == Air::Tube) {
                self.air = if on { Air::Tube } else { Air::No };
                self.air_to(on, lost);
            }
            return;
        }
        // Each step may lead to the next at once.
        while let Some(next) = self.step(wanted, lost) {
            self.air = next;
        }
    }

    /// The next step for Roon, if there is one now.
    fn step(&mut self, wanted: bool, lost: bool) -> Option<Air> {
        let there = matches!(self.view, View::Zones(_));
        match self.air.clone() {
            Air::No | Air::Tube => {
                if !wanted || !there {
                    return None;
                }
                if self.is_taken() {
                    return Some(Air::Refused(Silent::Elsewhere));
                }
                // Before anything of it plays here, or it would be heard here first.
                self.air_to(true, false);
                if self.here.is_none() {
                    self.speak_here(true);
                }
                Some(Air::Waits)
            }
            Air::Waits if !wanted => {
                self.air_to(false, lost);
                Some(Air::No)
            }
            Air::Waits if self.is_taken() => {
                self.air_to(false, false);
                Some(Air::Refused(Silent::Elsewhere))
            }
            Air::Waits => {
                let (own, zone) = self.own_speaker()?;
                if self.chosen.as_ref().is_some_and(|c| has(zone, c)) {
                    let (before, seen) = (None, true);
                    return Some(Air::Here { before, seen });
                }
                let zone = zone.id.clone();
                let from = self.live().filter(|z| z.playing.is_some());
                let from = from.and_then(|_| self.chosen.clone());
                let Some(from) = from else {
                    // There is nothing to be moved, and what is played next is played here.
                    let before = self.chosen.replace(own.clone());
                    self.moving = None;
                    self.order(Order::Keep(own));
                    let seen = true;
                    return Some(Air::Here { before, seen });
                };
                self.transfer(&zone);
                Some(Air::Comes(self.asks, from))
            }
            Air::Comes(ask, from) => match self.moved.filter(|m| m.0 == ask) {
                Some((_, true)) => {
                    let (before, seen) = (Some(from), false);
                    Some(Air::Here { before, seen })
                }
                Some((_, false)) => {
                    // What this computer played before is not of this, and is heard here again.
                    self.air_to(false, lost);
                    Some(Air::Refused(Silent::Refused))
                }
                // Nobody answers that any more. Where it is by then is looked at once there is a server again.
                None if !there => Some(Air::Waits),
                None => None,
            },
            Air::Refused(_) if !wanted => Some(Air::No),
            Air::Refused(_) => {
                let (_, zone) = self.own_speaker()?;
                self.chosen.as_ref().filter(|c| has(zone, c))?;
                self.air_to(true, false);
                let (before, seen) = (None, true);
                Some(Air::Here { before, seen })
            }
            Air::Here { before, seen } if wanted && !self.is_elsewhere() => {
                let (_, zone) = self.own_speaker()?;
                let seen_now = !seen && zone.playing.is_some();
                seen_now.then_some(Air::Here { before, seen: true })
            }
            Air::Here { before, seen } => {
                let own = self.own_speaker().map(|(own, zone)| (own, zone.clone()));
                let Some((own, zone)) = own else {
                    // Without a server, or this computer is no speaker any more.
                    self.air_to(false, true);
                    return Some(Air::No);
                };
                if lost {
                    if zone.pause || !seen {
                        let (zone, what) = (zone.id.clone(), "pause");
                        self.order(Order::Control { zone, what });
                    }
                    self.air_to(false, true);
                    return Some(Air::No);
                }
                let View::Zones(zones) = &self.view else {
                    return None;
                };
                let before =
                    before.filter(|b| zones.all.iter().any(|z| has(z, b)) && !has(&zone, b));
                // Another zone was chosen, which stays so.
                let next = match wanted {
                    true => Air::Refused(Silent::Elsewhere),
                    false => Air::No,
                };
                let Some(to) = before else {
                    self.air_to(false, !seen);
                    return Some(next);
                };
                if zone.playing.is_some() || !seen {
                    // It stays with the TV, which is silent by now, until it is there.
                    self.asks += 1;
                    let (from, ask) = (own, self.asks);
                    if !self.is_elsewhere() {
                        self.moving = Some((ask, to.clone()));
                    }
                    self.order(Order::Transfer { from, to, ask });
                    return Some(Air::Leaves(ask, wanted));
                }
                if self.chosen.as_ref().is_some_and(|c| has(&zone, c)) {
                    self.order(Order::Keep(to.clone()));
                    self.chosen = Some(to);
                }
                self.air_to(false, false);
                Some(next)
            }
            Air::Leaves(ask, true) if !wanted => Some(Air::Leaves(ask, false)),
            Air::Leaves(ask, _) if there && self.moved.is_none_or(|m| m.0 != ask) => None,
            Air::Leaves(_, rests) => {
                // What was not moved, or is not yet, is not heard here by itself.
                self.air_to(false, true);
                Some(match rests {
                    true => Air::Refused(Silent::Elsewhere),
                    false => Air::No,
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{channel, Receiver};

    use serde_json::json;

    use super::*;
    use crate::cast::find::Tv;
    use crate::cast::Why;
    use crate::core::zone;

    struct Test {
        player: Player,
        orders: Receiver<Input>,
    }

    fn tv() -> Tv {
        Tv {
            id: "abc".into(),
            name: "客厅".into(),
            at: ([192, 0, 2, 7], 8009).into(),
        }
    }

    impl Test {
        fn new(source: Source) -> Test {
            let (tx, orders) = channel();
            let mut player = Player::new(tx, Arc::new(|| ()));
            player.news(News::Source {
                source,
                output: Some("o1".into()),
            });
            Test { player, orders }
        }

        /// The first zone, which plays or has nothing to play, and this computer, once it is a speaker.
        fn zones(&mut self, first: &str, own: Option<&str>) {
            let one = |n, state| {
                let mut one = zone(n, state, "A", 30);
                if state == "stopped" {
                    one["now_playing"] = json!(null);
                }
                one
            };
            let mut all = vec![one(1, first)];
            if let Some(state) = own {
                let mut own = one(2, state);
                own["outputs"][0]["display_name"] = json!(here::name());
                all.push(own);
            }
            let mut zones = Zones::default();
            zones.hear("Subscribed", &json!({ "zones": all }));
            self.player.news(News::Zones(zones));
        }

        fn shows(&mut self, sounds: bool) {
            self.player.screen(|s| {
                s.show(Some(tv()));
                (s.how, s.sounds) = (How::Shows, sounds);
            });
        }

        fn ordered(&self) -> Vec<Order> {
            let order = |i| match i {
                Input::Order(Order::Queue { .. } | Order::Picture { .. } | Order::Look(_)) => None,
                Input::Order(order) => Some(order),
                _ => panic!(),
            };
            self.orders.try_iter().filter_map(order).collect()
        }

        fn moved(&mut self, ask: u64, done: bool) {
            self.player.news(News::Moved { ask, done });
        }

        /// What plays in the first zone is heard on the TV.
        fn heard() -> Test {
            let mut t = Test::new(Source::Roon);
            t.zones("playing", None);
            t.shows(true);
            t.player.news(News::Here(Some(here::Standing::On)));
            t.zones("playing", Some("stopped"));
            let ask = t.player.asks_of_transfer();
            t.moved(ask, true);
            t.zones("stopped", Some("playing"));
            t.ordered();
            t
        }
    }

    impl Player {
        fn asks_of_transfer(&self) -> u64 {
            self.moving.as_ref().expect("it is moved").0
        }
    }

    fn air(on: bool, hush: bool) -> Order {
        Order::Air { on, hush }
    }

    fn transfer(from: &str, to: &str, ask: u64) -> Order {
        let (from, to) = (from.into(), to.into());
        Order::Transfer { from, to, ask }
    }

    #[test]
    fn what_a_server_plays_is_moved_to_the_tv_and_back() {
        let mut t = Test::new(Source::Roon);
        t.zones("playing", None);
        t.ordered();
        t.player.screen(|s| s.show(Some(tv())));
        assert_eq!(t.ordered(), [], "the page is not there yet");
        t.shows(true);
        assert_eq!(t.ordered(), [air(true, false), Order::Here(true)]);
        assert_eq!(t.player.silent(), Some(Silent::Speaker));
        t.player.news(News::Here(Some(here::Standing::Known)));
        assert_eq!(t.ordered(), []);
        t.zones("playing", Some("stopped"));
        let ask = t.player.asks_of_transfer();
        assert_eq!(t.ordered(), [transfer("o1", "o2", ask)]);
        t.moved(ask, true);
        assert_eq!(t.ordered(), [Order::Keep("o2".into())]);
        assert_eq!(t.player.silent(), None);
        t.zones("stopped", Some("playing"));
        // It is stopped, and goes on where it was. Until that is so it is not heard here.
        t.player.screen(|s| s.show(None));
        let ask = t.player.asks_of_transfer();
        assert_eq!(t.ordered(), [transfer("o2", "o1", ask)]);
        t.moved(ask, true);
        assert_eq!(t.ordered(), [Order::Keep("o1".into()), air(false, true)]);
        // Once more, and this time it is only to be seen from then on.
        t.zones("playing", Some("stopped"));
        t.shows(true);
        let ask = t.player.asks_of_transfer();
        assert_eq!(t.ordered(), [air(true, false), transfer("o1", "o2", ask)]);
        t.moved(ask, true);
        t.zones("stopped", Some("playing"));
        t.ordered();
        let look = t.player.look();
        t.player.set_look(Look {
            tv_silent: true,
            ..look
        });
        let ask = t.player.asks_of_transfer();
        assert_eq!(t.ordered(), [transfer("o2", "o1", ask)]);
        assert_eq!(t.player.silent(), Some(Silent::Wanted));
    }

    #[test]
    fn when_the_tv_goes_by_itself_nothing_is_heard_elsewhere() {
        let mut t = Test::heard();
        t.player
            .screen(|s| (s.wanted, s.how) = (None, How::Not(Why::Left)));
        let pause = Order::Control {
            zone: "z2".into(),
            what: "pause",
        };
        assert_eq!(t.ordered(), [pause, air(false, true)]);
        // The same without a server.
        let mut t = Test::heard();
        t.player.news(News::Lost);
        assert_eq!(t.ordered(), [], "it may be back in a moment");
        t.player
            .screen(|s| (s.wanted, s.how) = (None, How::Not(Why::Left)));
        assert_eq!(t.ordered(), [air(false, true)]);
    }

    #[test]
    fn what_plays_here_already_stays_and_what_does_not_play_is_not_moved() {
        let mut t = Test::new(Source::Roon);
        t.player.choose(Some("o2".into()));
        t.player.news(News::Here(Some(here::Standing::On)));
        t.zones("playing", Some("playing"));
        t.ordered();
        t.shows(true);
        assert_eq!(
            (t.ordered(), t.player.silent()),
            (vec![air(true, false)], None)
        );
        t.player.screen(|s| s.show(None));
        assert_eq!(t.ordered(), [air(false, false)], "it goes on here");
        // Nothing plays: what is chosen next is heard there.
        let mut t = Test::new(Source::Roon);
        t.player.news(News::Here(Some(here::Standing::On)));
        t.zones("stopped", Some("stopped"));
        t.ordered();
        t.shows(true);
        assert_eq!(t.ordered(), [air(true, false), Order::Keep("o2".into())]);
        t.player.screen(|s| s.show(None));
        assert_eq!(t.ordered(), [Order::Keep("o1".into()), air(false, false)]);
        assert_eq!(t.player.shown().map(|z| z.id.as_str()), Some("z1"));
    }

    #[test]
    fn what_this_computer_plays_of_another_is_left_alone() {
        // It is a speaker already, or becomes one only now.
        for late in [false, true] {
            let mut t = Test::new(Source::Roon);
            if !late {
                t.player.news(News::Here(Some(here::Standing::On)));
            }
            t.zones("stopped", (!late).then_some("playing"));
            // With two of them, and later one, the first is the one that is chosen.
            t.player.choose_zone("z1");
            t.shows(true);
            if late {
                t.player.news(News::Here(Some(here::Standing::On)));
                t.zones("stopped", Some("playing"));
            }
            let mut all = t.ordered();
            all.retain(|o| !matches!(o, Order::Keep(_) | Order::Shown(_) | Order::Here(_)));
            let orders = [air(true, false), air(false, false)];
            assert_eq!(all, orders[..if late { 2 } else { 0 }]);
            assert_eq!(t.player.silent(), Some(Silent::Elsewhere));
            assert_eq!(t.player.shown().map(|z| z.id.as_str()), Some("z1"));
            t.player.screen(|s| s.show(None));
            assert_eq!(t.ordered(), [], "it was never of this");
        }
    }

    #[test]
    fn another_zone_that_is_chosen_stays_chosen() {
        // What plays goes back, and is no more heard on the TV.
        let mut t = Test::heard();
        t.player.choose_zone("z1");
        let ask = t.player.asks;
        let (keep, back) = (Order::Keep("o1".into()), transfer("o2", "o1", ask - 1));
        assert_eq!(t.ordered(), [keep.clone(), back]);
        assert_eq!(t.player.silent(), Some(Silent::Elsewhere));
        t.moved(ask - 1, true);
        t.zones("playing", Some("stopped"));
        assert_eq!(t.ordered(), [air(false, true)]);
        assert_eq!(t.player.silent(), Some(Silent::Elsewhere));
        t.player.screen(|s| s.show(None));
        assert_eq!(t.ordered(), []);
        assert_eq!(t.player.shown().map(|z| z.id.as_str()), Some("z1"));
        // Once more it is heard there again.
        t.shows(true);
        let ask = t.player.asks_of_transfer();
        assert_eq!(t.ordered(), [air(true, false), transfer("o1", "o2", ask)]);

        // The same while it is on its way there, and this computer chosen again after.
        let mut t = Test::new(Source::Roon);
        t.player.news(News::Here(Some(here::Standing::On)));
        t.zones("playing", Some("stopped"));
        t.shows(true);
        let there = t.player.asks_of_transfer();
        t.player.choose_zone("z1");
        t.ordered();
        t.moved(there, true);
        let back = t.player.asks;
        assert_eq!(t.ordered(), [transfer("o2", "o1", back)]);
        t.moved(back, true);
        assert_eq!(t.ordered(), [air(false, true)]);
        t.player.choose_zone("z2");
        assert_eq!(t.ordered(), [Order::Keep("o2".into()), air(true, false)]);
        assert_eq!(t.player.silent(), None);

        // The TV is stopped, and shown again, before that is back.
        let mut t = Test::heard();
        t.player.choose_zone("z1");
        let back = t.player.asks - 1;
        t.player.screen(|s| s.show(None));
        t.shows(true);
        t.zones("playing", Some("stopped"));
        t.ordered();
        t.moved(back, true);
        assert_eq!(t.ordered()[..2], [air(false, true), air(true, false)]);
    }

    #[test]
    fn what_the_person_moves_on_is_not_brought_back() {
        let mut t = Test::heard();
        t.player.transfer("z1");
        let ask = t.player.asks_of_transfer();
        t.ordered();
        // This computer is said to play it for a moment still.
        t.moved(ask, true);
        assert_eq!(t.ordered(), [Order::Keep("o1".into()), air(false, true)]);
        assert_eq!(t.player.silent(), Some(Silent::Elsewhere));
        t.zones("playing", Some("stopped"));
        t.player.screen(|s| s.show(None));
        assert_eq!(t.ordered(), []);
    }

    #[test]
    fn a_transfer_that_is_refused_is_not_tried_all_the_time() {
        let mut t = Test::new(Source::Roon);
        t.player.news(News::Here(Some(here::Standing::On)));
        t.zones("playing", Some("stopped"));
        t.shows(true);
        let ask = t.player.asks_of_transfer();
        t.ordered();
        t.moved(ask, false);
        assert_eq!(t.ordered(), [air(false, false)]);
        assert_eq!(t.player.silent(), Some(Silent::Refused));
        // What plays here is something else, and stays.
        t.zones("playing", Some("playing"));
        t.player.screen(|s| s.show(None));
        assert_eq!(t.ordered(), []);
        assert_eq!(t.player.shown().map(|z| z.id.as_str()), Some("z1"));
        // It is tried again when it is asked for again, and is heard there also once this computer is chosen.
        t.zones("playing", Some("stopped"));
        t.shows(true);
        let ask = t.player.asks_of_transfer();
        t.moved(ask, false);
        t.ordered();
        t.player.choose_zone("z2");
        assert_eq!(t.ordered(), [Order::Keep("o2".into()), air(true, false)]);
        assert_eq!(t.player.silent(), None);
    }

    #[test]
    fn what_is_stopped_while_it_is_moved_goes_back() {
        // Before the answer, and after it but before the server told what plays here.
        for early in [true, false] {
            let mut t = Test::new(Source::Roon);
            t.player.news(News::Here(Some(here::Standing::On)));
            t.zones("playing", Some("stopped"));
            t.shows(true);
            let ask = t.player.asks_of_transfer();
            if early {
                t.player.screen(|s| s.show(None));
                t.ordered();
                t.moved(ask, true);
            } else {
                t.moved(ask, true);
                t.ordered();
                t.player.screen(|s| s.show(None));
            }
            let back = t.player.asks_of_transfer();
            let last = t.ordered().pop();
            assert_eq!(last, Some(transfer("o2", "o1", back)), "{early}");
            t.moved(back, true);
            assert_eq!(t.ordered(), [Order::Keep("o1".into()), air(false, true)]);
        }
        // The same when the TV went: what comes yet is not heard here.
        let mut t = Test::new(Source::Roon);
        t.player.news(News::Here(Some(here::Standing::On)));
        t.zones("playing", Some("stopped"));
        t.shows(true);
        let ask = t.player.asks_of_transfer();
        t.moved(ask, true);
        t.ordered();
        t.player
            .screen(|s| (s.wanted, s.how) = (None, How::Not(Why::Left)));
        let (zone, what) = ("z2".into(), "pause");
        assert_eq!(
            t.ordered(),
            [Order::Control { zone, what }, air(false, true)]
        );
    }

    #[test]
    fn a_server_that_goes_before_it_answers_is_asked_again() {
        let mut t = Test::new(Source::Roon);
        t.player.news(News::Here(Some(here::Standing::On)));
        t.zones("playing", Some("stopped"));
        t.shows(true);
        t.player.news(News::Lost);
        t.ordered();
        t.zones("playing", Some("stopped"));
        let ask = t.player.asks_of_transfer();
        assert_eq!(t.ordered(), [transfer("o1", "o2", ask)]);
    }

    #[test]
    fn youtube_goes_there_unless_something_else_plays_it() {
        let mut t = Test::new(Source::YouTube);
        t.ordered();
        t.shows(false);
        assert_eq!(t.ordered(), []);
        assert_eq!(t.player.silent(), Some(Silent::Page));
        t.shows(true);
        assert_eq!(
            (t.ordered(), t.player.silent()),
            (vec![air(true, false)], None)
        );
        t.player.screen(|s| s.mute = true);
        assert_eq!(t.player.silent(), Some(Silent::Mute));
        t.player.screen(|s| s.mute = false);
        let compat = Standing {
            compat: true,
            ..Standing::default()
        };
        t.player.news(News::Tube(compat));
        assert_eq!(t.ordered(), [air(false, false)]);
        assert_eq!(t.player.silent(), Some(Silent::Compat));
        t.player.news(News::Tube(Standing::default()));
        assert_eq!(t.ordered(), [air(true, false)]);
        t.player
            .screen(|s| (s.wanted, s.how) = (None, How::Not(Why::Silent)));
        assert_eq!(t.ordered(), [air(false, true)]);
        // The other source is asked for it anew.
        t.shows(true);
        t.ordered();
        t.player.news(News::Source {
            source: Source::Roon,
            output: Some("o1".into()),
        });
        t.zones("playing", None);
        assert_eq!(t.ordered(), [air(true, false), Order::Here(true)]);
    }
}
