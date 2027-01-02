use std::net::SocketAddrV4;
use std::sync::{Arc, Mutex};

use super::super::tests::{until, Test};
use super::*;
use crate::kept::Folder;
use crate::link::tests::{bad_way, deal, offer, two};
use crate::play::{From, Order, Play, State};
use crate::tiny;

/// Two people, each with a folder of their own, who play one game.
struct Two {
    tests: [Test; 2],
    plays: [Option<Play>; 2],
}

impl Two {
    fn new(saves: [u8; 2]) -> Two {
        Two::with(saves, |place| place, |_| {})
    }

    /// `way`: as in [`two`]. `meanwhile`: after they have met, and before they begin.
    fn with(
        saves: [u8; 2],
        way: impl FnOnce(SocketAddrV4) -> SocketAddrV4,
        meanwhile: impl FnOnce(&[Test; 2]),
    ) -> Two {
        let tests = [Test::new(), Test::new()];
        let game = tiny::gba();
        let offers = [0, 1].map(|n| {
            let test: &Test = &tests[n];
            let save = vec![saves[n]; 0x8000];
            test.folder().put_save(&test.id(), &save).unwrap();
            let path = test.own.0.join("Game.gba");
            offer(&game, save, &[(&game, path.to_str().unwrap())])
        });
        let links = two(offers, way);
        links.iter().for_each(|l| drop(deal(l)));
        meanwhile(&tests);
        let mut links = links.map(Some);
        let plays = [0, 1].map(|n| {
            let test: &Test = &tests[n];
            let held: Arc<Mutex<Option<Held>>> = test.held.clone();
            let order = Order {
                path: test.own.0.join("Game.gba"),
                id: test.id(),
                from: From::Left,
                folder: test.folder(),
                others: Default::default(),
                link: links[n].take(),
            };
            Some(Play::new(order, 0, move || *held.lock().unwrap()))
        });
        Two { tests, plays }
    }

    fn play(&self, n: usize) -> &Play {
        self.plays[n].as_ref().unwrap()
    }

    fn folder(&self, n: usize) -> Folder {
        self.tests[n].folder()
    }
}

fn is(said: Option<Text>, words: Text) -> bool {
    said.is_some_and(|said| said.s() == words.s())
}

#[test]
fn two_play_stand_together_and_keep_their_own() {
    let mut two = Two::new([10, 20]);
    for n in [0, 1] {
        until(two.play(n), |now| now.seconds >= 2);
    }
    // Neither runs away from the other.
    let far = two.play(0).now().number.abs_diff(two.play(1).now().number);
    assert!(far < 15, "{far}");

    // One stands: so does the other, and says why.
    two.play(0).stand();
    until(two.play(0), |now| now.state == State::Stands);
    let waits = until(two.play(1), |now| is(now.waits, STANDS));
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(two.play(1).now().number, waits.number);
    assert_eq!(two.play(0).now().number, waits.number);
    assert_eq!(two.play(0).now().past.len(), 1);
    two.play(0).go(0);
    until(two.play(1), |now| {
        now.number > waits.number + 30 && now.waits.is_none()
    });

    // One goes. The other is told, and both have what is theirs.
    assert!(two.plays[0].take().unwrap().end().is_none());
    let now = until(two.play(1), |now| {
        now.state == State::Stands && now.apart.is_some()
    });
    assert!(is(now.apart, words(End::Left)));
    assert!(two.plays[1].take().unwrap().end().is_none());
    for (n, save) in [(0, 11), (1, 21)] {
        let id = two.tests[n].id();
        assert_eq!(two.folder(n).save(&id).unwrap()[0], save);
        // It goes on from there alone.
        assert!(two.folder(n).left(&id).unwrap().is_some());
        let play = two.tests[n].play(From::Left);
        until(&play, |now| now.number > 5);
    }
}

#[test]
fn it_goes_at_the_pace_of_the_console() {
    let two = Two::new([0, 0]);
    let first = until(two.play(0), |now| now.number > 30).number;
    let began = Instant::now();
    let last = until(two.play(0), |now| now.number >= first + 120).number;
    let rate = (last - first) as f64 / began.elapsed().as_secs_f64();
    // The busy computers of the tests are given some room.
    assert!((50.0..64.).contains(&rate), "{rate}");
}

#[test]
fn a_save_that_changed_meanwhile_is_not_played_with() {
    let two = Two::with(
        [10, 20],
        |place| place,
        |tests| {
            let (folder, id) = (tests[0].folder(), tests[0].id());
            folder.put_save(&id, &[99; 0x8000]).unwrap();
        },
    );
    let now = until(two.play(0), |now| now.state == State::Fails);
    assert!(is(now.trouble, CHANGED));
    until(two.play(1), |now| {
        now.state == State::Fails || now.apart.is_some()
    });
    assert_eq!(two.folder(0).save(&two.tests[0].id()).unwrap()[0], 99);
}

#[test]
fn both_stand_at_the_same_picture_however_late_it_is_heard() {
    let two = Two::with([0, 0], bad_way, |_| {});
    let number = |who: usize| two.play(who).now().number;
    let stands = |who: usize| {
        two.play(who).stand();
        until(two.play(who), |now| now.state == State::Stands).number
    };
    for (round, who) in [0, 1, 0, 1].into_iter().enumerate() {
        let more = number(who) + 20 + round as u64 * 3;
        until(two.play(who), |now| now.number > more);
        let stood = stands(who);
        until(two.play(1 - who), |now| now.number >= stood);
        // Then the other one stops as well, and the first goes on alone: it waits.
        assert_eq!(stands(1 - who), stood);
        two.play(who).go(0);
        until(two.play(who), |now| is(now.waits, STANDS));
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!([number(0), number(1)], [stood; 2]);
        two.play(1 - who).go(0);
    }
    // Both at once.
    let from = two.play(0).now().number;
    until(two.play(0), |now| now.number > from + 20);
    two.play(0).stand();
    two.play(1).stand();
    let stood = [0, 1].map(|n| until(two.play(n), |now| now.state == State::Stands).number);
    assert_eq!(stood[0], stood[1]);
}

#[test]
fn one_who_is_busy_still_gets_to_where_the_other_left() {
    let mut two = Two::new([10, 20]);
    until(two.play(1), |now| now.number > 30);
    // Its game gets nothing done for a while. Its link does.
    let held = two.tests[1].held.clone();
    let busy = held.lock().unwrap();
    std::thread::sleep(Duration::from_millis(100));
    let began = Instant::now();
    two.play(0).stand();
    let stood = until(two.play(0), |now| now.state == State::Stands).number;
    std::thread::sleep(Duration::from_millis(1200));
    assert!(two.plays[0].take().unwrap().end().is_none());
    assert!(two.play(1).now().number < stood);
    assert!(began.elapsed() < Duration::from_secs(3));
    drop(busy);
    let now = until(two.play(1), |now| {
        now.apart.is_some() && now.state == State::Stands
    });
    assert!(is(now.apart, words(End::Left)));
    assert_eq!(now.number, stood);
}
