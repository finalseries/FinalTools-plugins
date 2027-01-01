use super::*;
use crate::find;
use crate::tiny;

pub fn offer(game: &[u8], save: Vec<u8>, files: &[(&[u8], &str)]) -> Offer {
    let files = files.iter().map(|(g, p)| (find::id(g), PathBuf::from(p)));
    Offer {
        game: find::id(game),
        save,
        files: files.collect(),
        clock: 1_800_000_000_000,
        late: 0,
    }
}

/// A room and who comes to it, on this computer alone. `between`: takes the room's place, for a way that is worse.
pub fn two(offers: [Offer; 2], between: impl FnOnce(SocketAddrV4) -> SocketAddrV4) -> [Link; 2] {
    let [first, second] = offers;
    let here = || Servers::Test(Vec::new());
    let room = Link::new(first, [5; 16], true, Vec::new(), here()).unwrap();
    let Code::Invitation { secret, places } = Code::find(&waits(&room)).unwrap() else {
        panic!("no invitation")
    };
    let guest = Link::new(second, secret, false, vec![between(places[0])], here()).unwrap();
    [room, guest]
}

fn until<T>(what: impl Fn() -> Option<T>) -> T {
    let began = Instant::now();
    loop {
        if let Some(what) = what() {
            return what;
        }
        assert!(began.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(3));
    }
}

pub fn waits(link: &Link) -> String {
    until(|| match link.phase() {
        Phase::Waits { code, .. } => Some(code),
        Phase::Ends(end) => panic!("{end:?}"),
        _ => None,
    })
}

pub fn deal(link: &Link) -> Deal {
    until(|| {
        assert_eq!(link.ends(), None);
        link.deal()
    })
}

/// A way on which every fifth packet is lost, some come twice, and all take a while, each another one.
pub fn bad_way(to: SocketAddrV4) -> SocketAddrV4 {
    let way = Arc::new(UdpSocket::bind("127.0.0.1:0").unwrap());
    let SocketAddr::V4(own) = way.local_addr().unwrap() else {
        unreachable!()
    };
    way.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    std::thread::spawn(move || {
        let mut all = [0; 2048];
        let (mut guest, mut count) = (None, 0_u32);
        loop {
            let (long, from) = match way.recv_from(&mut all) {
                Ok(came) => came,
                Err(e) if e.kind() == io::ErrorKind::ConnectionReset => continue,
                Err(_) => return,
            };
            let to = if from == SocketAddr::V4(to) {
                guest
            } else {
                guest = Some(from);
                Some(to.into())
            };
            count += 1;
            let Some(to) = to.filter(|_| count % 5 != 0) else {
                continue;
            };
            let (way, packet) = (way.clone(), all[..long].to_vec());
            let late = Duration::from_millis(20 + u64::from(count * 7 % 17));
            let twice = count % 11 == 0;
            std::thread::spawn(move || {
                std::thread::sleep(late);
                for _ in 0..=u8::from(twice) {
                    let _ = way.send_to(&packet, to);
                }
            });
        }
    });
    own
}

/// A way on which what was sent together comes the last first.
fn backward_way(to: SocketAddrV4) -> SocketAddrV4 {
    let way = UdpSocket::bind("127.0.0.1:0").unwrap();
    let SocketAddr::V4(own) = way.local_addr().unwrap() else {
        unreachable!()
    };
    way.set_read_timeout(Some(Duration::from_millis(4)))
        .unwrap();
    std::thread::spawn(move || {
        let mut all = [0; 2048];
        let (mut guest, mut held) = (None, Vec::new());
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(20) {
            if let Ok((long, from)) = way.recv_from(&mut all) {
                let to = match from == SocketAddr::V4(to) {
                    true => guest,
                    false => {
                        guest = Some(from);
                        Some(to.into())
                    }
                };
                held.extend(to.map(|to| (all[..long].to_vec(), to)));
                if held.len() < 40 {
                    continue;
                }
            }
            for (packet, to) in held.drain(..).rev() {
                let _ = way.send_to(&packet, to);
            }
        }
    });
    own
}

/// A save that does not become small.
fn noise(long: usize) -> Vec<u8> {
    let mut seed = 1_u32;
    let mut next = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 24) as u8
    };
    (0..long).map(|_| next()).collect()
}

/// Plays `count` pictures at both ends as fast as they go, and says what each saw of the other.
fn plays(links: &[Link; 2], delay: u32, count: u32) -> [Vec<u16>; 2] {
    let down = |who: u32, at: u32| ((at * 7 + who * 13) % 1000) as u16;
    std::thread::scope(|scope| {
        let each = [0, 1].map(|who| {
            let link = &links[who as usize];
            scope.spawn(move || {
                (0..delay).for_each(|_| link.put(0));
                (0..count)
                    .map(|at| {
                        link.put(down(who, at));
                        link.take(at, Duration::from_secs(10)).expect("its buttons")
                    })
                    .collect::<Vec<_>>()
            })
        });
        each.map(|e| e.join().unwrap())
    })
}

fn expected(who: u32, delay: u32, count: u32) -> Vec<u16> {
    let down = |at: u32| ((at * 7 + who * 13) % 1000) as u16;
    let first = std::iter::repeat_n(0, delay as usize);
    first.chain((0..count - delay).map(down)).collect()
}

#[test]
fn two_meet_swap_saves_and_hear_each_others_buttons() {
    let (a, b) = (tiny::gba(), tiny::gb(3));
    let files: [(&[u8], &str); 2] = [(&a, "A.gba"), (&b, "B.gba")];
    let links = two(
        [
            offer(&a, noise(0x8000), &files),
            offer(&b, Vec::new(), &files),
        ],
        |place| place,
    );
    let [first, second] = [0, 1].map(|n| deal(&links[n]));
    assert_eq!((first.seat, first.path), (0, "B.gba".into()));
    assert!(first.save.is_empty());
    assert_eq!((second.seat, second.path), (1, "A.gba".into()));
    assert_eq!(second.save, noise(0x8000));
    assert_eq!((first.clock, first.delay), (second.clock, second.delay));
    assert_eq!(first.delay, DELAYS.0);

    let seen = plays(&links, first.delay, 500);
    assert_eq!(seen[0], expected(1, first.delay, 500));
    assert_eq!(seen[1], expected(0, first.delay, 500));

    links[1].stand(true);
    until(|| links[0].friend().stands.then_some(()));
    links[1].stand(false);
    until(|| (!links[0].friend().stands).then_some(()));

    let [room, guest] = links;
    drop(guest);
    assert_eq!(until(|| room.ends()), End::Left);
}

#[test]
fn a_bad_way_changes_nothing() {
    let game = tiny::gba();
    let files: [(&[u8], &str); 1] = [(&game, "A.gba")];
    let saves = [noise(0x20000), noise(0x10000)];
    let offers = saves.clone().map(|save| offer(&game, save, &files));
    let links = two(offers, bad_way);
    let deals = [0, 1].map(|n| deal(&links[n]));
    assert_eq!(deals[0].save, saves[1]);
    assert_eq!(deals[1].save, saves[0]);
    let delay = deals[0].delay;
    assert_eq!(delay, deals[1].delay);
    assert!((3..8).contains(&delay), "{delay}");
    let seen = plays(&links, delay, 300);
    assert_eq!(seen[0], expected(1, delay, 300));
    assert_eq!(seen[1], expected(0, delay, 300));
    assert_eq!(links[0].ends(), None);
}

#[test]
fn what_keeps_two_from_playing_is_said_to_both() {
    let (a, b) = (tiny::gba(), tiny::gb(3));
    let links = two(
        [
            offer(&a, Vec::new(), &[(&a, "A.gba")]),
            offer(&b, Vec::new(), &[(&a, "A.gba"), (&b, "B.gba")]),
        ],
        |place| place,
    );
    assert_eq!(until(|| links[0].ends()), End::Lacks);
    assert_eq!(until(|| links[1].ends()), End::Lacked);
}

#[test]
fn going_apart_ends_it() {
    let game = tiny::gba();
    let files: [(&[u8], &str); 1] = [(&game, "A.gba")];
    let links = two([0, 1].map(|_| offer(&game, Vec::new(), &files)), |place| {
        place
    });
    links.iter().for_each(|l| drop(deal(l)));
    links.iter().for_each(|l| l.mark(60, 7));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(links[0].ends(), None);
    links[0].mark(120, 8);
    links[1].mark(120, 9);
    for link in &links {
        assert_eq!(until(|| link.ends()), End::Apart);
    }
}

#[test]
fn a_third_one_does_not_get_in() {
    let game = tiny::gba();
    let files: [(&[u8], &str); 1] = [(&game, "A.gba")];
    let mine = || offer(&game, Vec::new(), &files);
    let mut there = None;
    let links = two([mine(), mine()], |place| {
        there = Some(place);
        place
    });
    links.iter().for_each(|l| drop(deal(l)));
    let places = vec![there.unwrap()];
    let third = Link::new(mine(), [5; 16], false, places, Servers::Test(Vec::new())).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(matches!(third.phase(), Phase::Waits { .. }));
    assert!(links.iter().all(|l| l.ends().is_none()));
}

#[test]
fn a_server_says_where_one_is_and_an_answer_leads_there() {
    let server = UdpSocket::bind("127.0.0.1:0").unwrap();
    let SocketAddr::V4(place) = server.local_addr().unwrap() else {
        unreachable!()
    };
    std::thread::spawn(move || {
        let mut all = [0; 64];
        server
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        while let Ok((long, SocketAddr::V4(from))) = server.recv_from(&mut all) {
            // The first time it does not hear.
            let _ = server.send_to(&stun::tests::says(&all[..long], from), from);
        }
    });
    let game = tiny::gba();
    let files: [(&[u8], &str); 1] = [(&game, "A.gba")];
    let mine = || offer(&game, Vec::new(), &files);
    let servers = || Servers::Test(vec![place]);
    let room = Link::new(mine(), [5; 16], true, Vec::new(), servers()).unwrap();
    let invitation = until(|| match room.phase() {
        Phase::Waits { code, near: false } => Some(code),
        _ => None,
    });
    assert!(matches!(
        Code::find(&invitation),
        Some(Code::Invitation { places, .. }) if places.len() == 1
    ));
    // The guest cannot get to the room: nobody is where it looks. The room gets to the guest when it knows where that is.
    let nobody = UdpSocket::bind("127.0.0.1:0").unwrap();
    let SocketAddr::V4(wrong) = nobody.local_addr().unwrap() else {
        unreachable!()
    };
    let guest = Link::new(mine(), [5; 16], false, vec![wrong], servers()).unwrap();
    let answer = Code::find(&waits(&guest)).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(matches!(room.phase(), Phase::Waits { .. }));
    assert!(!room.answer(&Code::find(&invitation).unwrap()));
    let other = Code::Answer {
        room: [0; 4],
        places: vec![wrong],
    };
    assert!(!room.answer(&other));
    assert!(room.answer(&answer));
    assert_eq!(deal(&room).seat, 0);
    assert_eq!(deal(&guest).seat, 1);
}

/// What the other tests leave out: the servers that everybody asks, and this computer's own network.
#[test]
#[ignore = "asks servers on the internet"]
fn the_servers_say_where_this_computer_is() {
    let game = tiny::gba();
    let has = || offer(&game, vec![1; 64], &[(&game, "here")]);
    let room = Link::new(has(), [6; 16], true, Vec::new(), Servers::Public).unwrap();
    let Code::Invitation { secret, places } = Code::find(&waits(&room)).unwrap() else {
        panic!("no invitation")
    };
    assert!(matches!(room.phase(), Phase::Waits { near: false, .. }));
    assert!(places.iter().any(|p| !p.ip().is_private()));
    let guest = Link::new(has(), secret, false, places, Servers::Public).unwrap();
    assert_eq!((deal(&room).seat, deal(&guest).seat), (0, 1));
}

#[test]
fn a_save_gets_there_whichever_part_comes_first() {
    let game = tiny::gba();
    let saves = [1, 2].map(|n| noise(PART * 3 / 2 + n));
    let offers = saves.clone().map(|s| offer(&game, s, &[(&game, "here")]));
    let links = two(offers, backward_way);
    assert_eq!(deal(&links[0]).save, saves[1]);
    assert_eq!(deal(&links[1]).save, saves[0]);
}

#[test]
fn who_stands_has_given_all_there_is() {
    let game = tiny::gba();
    let offers = [0, 1].map(|_| offer(&game, Vec::new(), &[(&game, "here")]));
    let links = two(offers, |place| place);
    links.iter().for_each(|l| drop(deal(l)));
    let long = Duration::from_secs(10);
    (0..5).for_each(|_| links[0].put(1));
    links[0].stand(true);
    until(|| links[1].friend().stands.then_some(()));
    assert!(!links[1].friend().out);
    (0..5).for_each(|at| assert_eq!(links[1].take(at, long), Some(1)));
    assert!(links[1].friend().out);
    assert_eq!(links[1].take(5, Duration::from_millis(50)), None);
    until(|| (links[0].friend().at == 5).then_some(()));
    links[0].stand(false);
    links[0].put(2);
    assert_eq!(links[1].take(5, long), Some(2));
    assert!(!links[1].friend().out);
    // One sees that the games are not the same.
    links[1].parts();
    for link in &links {
        assert_eq!(until(|| link.ends()), End::Apart);
    }
}

#[test]
fn buttons_of_no_picture_are_not_taken() {
    let game = tiny::gba();
    let offers = [0, 1].map(|_| offer(&game, Vec::new(), &[(&game, "here")]));
    let links = two(offers, |place| place);
    links.iter().for_each(|l| drop(deal(l)));
    let mut state = links[0].0.lock();
    for first in [u32::MAX, u32::MAX - 1, u32::MAX - 2] {
        let down = vec![7; 2];
        links[0].0.take_keys(
            &mut state,
            Keys {
                first,
                down,
                ..Keys::default()
            },
        );
    }
    assert!(state.flow.theirs.is_empty());
}

#[test]
fn another_guest_gets_in_when_the_first_gave_up() {
    another_guest(false);
}

#[test]
fn another_guest_gets_in_from_the_same_address() {
    another_guest(true);
}

fn another_guest(same: bool) {
    let game = tiny::gba();
    let mine = || offer(&game, Vec::new(), &[(&game, "here")]);
    let here = || Servers::Test(Vec::new());
    let v4 = |socket: &UdpSocket| match socket.local_addr().unwrap() {
        SocketAddr::V4(own) => own,
        SocketAddr::V6(_) => unreachable!(),
    };
    let room = Link::new(mine(), [5; 16], true, Vec::new(), here()).unwrap();
    let Code::Invitation { secret, places } = Code::find(&waits(&room)).unwrap() else {
        panic!("no invitation")
    };
    let to_room = places[0];
    // The room hears the first one, who never hears the room.
    let way = UdpSocket::bind("127.0.0.1:0").unwrap();
    way.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let first = Link::new(mine(), secret, false, vec![v4(&way)], here()).unwrap();
    let mut all = [0; 2048];
    let long = way.recv(&mut all).unwrap();
    way.send_to(&all[..long], to_room).unwrap();
    until(|| (room.0.lock().place == Some(v4(&way))).then_some(()));
    drop(first);
    // The next one does not get to the room by itself.
    let nobody = UdpSocket::bind("127.0.0.1:0").unwrap();
    let next = Link::new(mine(), secret, false, vec![v4(&nobody)], here()).unwrap();
    let answer = Code::find(&waits(&next)).unwrap();
    let Code::Answer { room: tag, places } = &answer else {
        panic!("no answer")
    };
    if same {
        // Its router gives it the address that the first one had.
        let (own, guest) = (v4(&way), places[0]);
        std::thread::spawn(move || loop {
            let (long, from) = match way.recv_from(&mut all) {
                Ok(came) => came,
                Err(e) if e.kind() == io::ErrorKind::ConnectionReset => continue,
                Err(_) => return,
            };
            let to = if from == guest.into() { to_room } else { guest };
            let _ = way.send_to(&all[..long], to);
        });
        assert!(room.answer(&Code::Answer {
            room: *tag,
            places: vec![own],
        }));
    } else {
        assert!(room.answer(&answer));
    }
    assert_eq!((deal(&room).seat, deal(&next).seat), (0, 1));
}

#[test]
fn nothing_is_played_once_it_has_ended() {
    let game = tiny::gba();
    let offers = [0, 1].map(|_| offer(&game, Vec::new(), &[(&game, "here")]));
    let links = two(offers, |place| place);
    links.iter().for_each(|l| drop(deal(l)));
    links[0].put(1);
    until(|| (!links[1].0.lock().flow.theirs.is_empty()).then_some(()));
    links[0].mark(60, 1);
    links[1].mark(60, 2);
    until(|| links[1].ends());
    assert!(!links[1].0.lock().flow.theirs.is_empty());
    assert_eq!(links[1].take(0, Duration::ZERO), None);
}

/// A way for small packets only.
fn narrow_way(to: SocketAddrV4) -> SocketAddrV4 {
    let way = UdpSocket::bind("127.0.0.1:0").unwrap();
    let SocketAddr::V4(own) = way.local_addr().unwrap() else {
        unreachable!()
    };
    way.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    std::thread::spawn(move || {
        let mut all = [0; 2048];
        let mut guest = None;
        loop {
            let (long, from) = match way.recv_from(&mut all) {
                Ok(came) => came,
                Err(e) if e.kind() == io::ErrorKind::ConnectionReset => continue,
                Err(_) => return,
            };
            let to = if from == SocketAddr::V4(to) {
                guest
            } else {
                guest = Some(from);
                Some(to.into())
            };
            if let Some(to) = to.filter(|_| long < 500) {
                let _ = way.send_to(&all[..long], to);
            }
        }
    });
    own
}

#[test]
fn saves_that_do_not_get_through_end_it() {
    let game = tiny::gba();
    let offers = [0, 1].map(|n| offer(&game, noise(3 * PART + n), &[(&game, "here")]));
    let links = two(offers, narrow_way);
    until(|| {
        let all = links.iter().all(|l| l.phase() == Phase::Swaps(0));
        all.then_some(())
    });
    std::thread::sleep(Duration::from_millis(600));
    // They hear each other all the time, and that is not enough.
    for link in &links {
        let state = link.0.lock();
        assert!(state.heard.unwrap().1.elapsed() < Duration::from_millis(400));
        assert!(state.moved.elapsed() > Duration::from_millis(500));
    }
    links[0].0.lock().moved -= STUCK;
    for link in &links {
        assert_eq!(until(|| link.ends()), End::Stuck);
    }
}

#[test]
fn a_clock_that_cannot_be_is_not_taken() {
    let game = tiny::gba();
    for (clock, late) in [(i64::MIN, 0), (i64::MAX, 0), (0, i64::MIN), (0, i64::MAX)] {
        let mine = || offer(&game, Vec::new(), &[(&game, "here")]);
        let bad = Offer {
            clock,
            late,
            ..mine()
        };
        let links = two([bad, mine()], |place| place);
        for link in &links {
            assert_eq!(until(|| link.ends()), End::Version);
        }
    }
}
