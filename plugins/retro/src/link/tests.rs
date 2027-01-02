use super::*;
use crate::find;
use crate::tiny;

pub fn offer(game: &[u8], save: Vec<u8>, files: &[(&[u8], &str)]) -> Offer {
    let files = files.iter().map(|(g, p)| (find::id(g), PathBuf::from(p)));
    Offer {
        game: find::id(game),
        save,
        files: files.collect(),
        make: Make::of(game),
        makes: Vec::new(),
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

fn until<T>(mut what: impl FnMut() -> Option<T>) -> T {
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
    let nothing = Make::default();
    let lack = Lack {
        game: nothing,
        near: None,
    };
    assert_eq!(until(|| links[0].ends()), End::Lacks(lack));
    assert_eq!(until(|| links[1].ends()), End::Lacked(lack));
}

/// A game in one of its editions.
pub fn edition(code: &[u8; 4], number: u8) -> Vec<u8> {
    let mut game = tiny::gba();
    game[0xa0..0xa4].copy_from_slice(b"HILL");
    game[0xac..0xb0].copy_from_slice(code);
    game[0xbc] = number;
    game
}

#[test]
fn both_hear_which_edition_the_other_has() {
    let (us, eu, other) = (
        edition(b"AHSE", 0),
        edition(b"AHSP", 1),
        edition(b"AXXE", 0),
    );
    let of = |game: &[u8], makes: &[&[u8]]| Offer {
        makes: makes.iter().map(|m| Make::of(m)).collect(),
        ..offer(game, Vec::new(), &[(game, "A.gba")])
    };
    let ends = |room: Offer, guest: Offer| {
        let links = two([room, guest], |place| place);
        [0, 1].map(|n| until(|| links[n].ends()))
    };
    // Each lacks the other's. Whoever says it first, both are told the same.
    let (own, far) = (Make::of(&us), Make::of(&eu));
    let same = |game: Make, near: Make| Lack {
        game,
        near: Some(near),
    };
    let both = ends(of(&us, &[]), of(&eu, &[]));
    for (end, own, far) in [(both[0], own, far), (both[1], far, own)] {
        let fits = end == End::Lacks(same(far, own)) || end == End::Lacked(same(own, far));
        assert!(fits, "{end:?}");
    }
    // The guest plays something that the room has, and has the room's game in another edition. That is nothing for the room to know.
    let room = Offer {
        files: [&us, &other].map(|g| (find::id(g), "B.gba".into())).into(),
        ..of(&us, &[])
    };
    let both = ends(room, of(&other, &[&other, &eu]));
    let none = Lack {
        game: own,
        near: None,
    };
    assert_eq!(both[0], End::Lacked(none));
    assert_eq!(both[1], End::Lacks(same(own, far)));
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

/// One of two who play, as the game does it.
struct One<'a> {
    link: &'a Link,
    delay: u32,
    at: u32,
    told: u32,
    stands: bool,
}

impl One<'_> {
    fn stand(&mut self, stands: bool) {
        self.stands = stands;
        self.link.stand(stands);
    }

    /// Goes on by a picture when it may.
    fn goes(&mut self) -> bool {
        while !self.stands && self.told <= self.at + self.delay {
            self.link.put(1);
            self.told += 1;
        }
        let took = self.link.take(self.at, Duration::ZERO).is_some();
        self.at += u32::from(took);
        assert!(self.told >= self.at);
        took
    }
}

fn ones(links: &[Link; 2]) -> [One<'_>; 2] {
    [0, 1].map(|n| One {
        link: &links[n],
        delay: deal(&links[n]).delay,
        at: 0,
        told: 0,
        stands: false,
    })
}

fn same_game(way: impl FnOnce(SocketAddrV4) -> SocketAddrV4) -> [Link; 2] {
    let game = tiny::gba();
    let offers = [0, 1].map(|_| offer(&game, Vec::new(), &[(&game, "here")]));
    two(offers, way)
}

#[test]
fn one_who_goes_on_alone_gets_no_further() {
    let links = same_game(|place| place);
    let [mut a, mut b] = ones(&links);
    let long = |one: &mut One, other: &mut One| {
        let until = Instant::now() + Duration::from_millis(300);
        while Instant::now() < until {
            one.goes();
            other.goes();
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    long(&mut a, &mut b);
    assert!(a.at > 3);
    a.stand(true);
    long(&mut a, &mut b);
    assert!(a.link.settled());
    b.stand(true);
    long(&mut a, &mut b);
    let stood = a.at;
    assert_eq!(b.at, stood);
    // There are buttons of the other one for more.
    a.stand(false);
    long(&mut a, &mut b);
    assert_eq!((a.at, b.at), (stood, stood));
    b.stand(false);
    long(&mut a, &mut b);
    assert!(a.at > stood);
    // One sees that the games are not the same.
    links[1].parts();
    for link in &links {
        assert_eq!(until(|| link.ends()), End::Apart);
    }
}

/// However the two stop and go on, and whatever the way does: who stands and is settled can leave, and the other one ends there too.
#[test]
fn it_ends_at_the_same_picture_for_both() {
    let mut seed = 7_u32;
    let mut chance = |of: u32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) % of
    };
    std::thread::scope(|scope| {
        for round in 0..24 {
            let (leaves, steps) = (round % 2, 150 + chance(200));
            let mut turns: Vec<_> = (0..2000).map(|_| (chance(30), chance(3))).collect();
            scope.spawn(move || {
                let links = same_game(bad_way);
                let mut both = ones(&links);
                let mut step = |both: &mut [One; 2], who: usize| {
                    let (turn, lazy) = turns.pop().unwrap_or((1, 1));
                    if turn == 0 {
                        let stands = !both[who].stands;
                        both[who].stand(stands);
                    }
                    if lazy != 0 {
                        both[who].goes();
                    }
                };
                for _ in 0..steps {
                    step(&mut both, 0);
                    step(&mut both, 1);
                    std::thread::sleep(Duration::from_millis(2));
                }
                // One wants to leave. The other does not know yet, or is busy, or stops too.
                both[leaves].stand(true);
                let began = Instant::now();
                loop {
                    while both[leaves].goes() {}
                    if both[leaves].link.settled() {
                        break;
                    }
                    assert!(began.elapsed() < Duration::from_secs(10));
                    step(&mut both, 1 - leaves);
                    std::thread::sleep(Duration::from_millis(2));
                }
                let left = both[leaves].at;
                // As when it is dropped.
                both[leaves].link.leaves();
                let other = &mut both[1 - leaves];
                until(|| other.link.ends());
                while other.goes() {}
                assert_eq!(other.at, left, "round {round}");
            });
        }
    });
}

#[test]
fn a_server_that_is_silent_is_not_asked_all_the_time() {
    let server = UdpSocket::bind("127.0.0.1:0").unwrap();
    server
        .set_read_timeout(Some(Duration::from_millis(50)))
        .unwrap();
    let SocketAddr::V4(place) = server.local_addr().unwrap() else {
        unreachable!()
    };
    let game = tiny::gba();
    let mine = offer(&game, Vec::new(), &[(&game, "here")]);
    let room = Link::new(mine, [5; 16], true, Vec::new(), Servers::Test(vec![place])).unwrap();
    let (began, mut count) = (Instant::now(), 0);
    let mut all = [0; 64];
    while began.elapsed() < ASKED + Duration::from_millis(1800) {
        count += u32::from(server.recv_from(&mut all).is_ok());
    }
    assert!(matches!(room.phase(), Phase::Waits { near: true, .. }));
    assert!((3..=10).contains(&count), "{count}");
}

#[test]
fn an_old_answer_of_a_server_changes_nothing() {
    let server = UdpSocket::bind("127.0.0.1:0").unwrap();
    let SocketAddr::V4(place) = server.local_addr().unwrap() else {
        unreachable!()
    };
    let game = tiny::gba();
    let mine = offer(&game, Vec::new(), &[(&game, "here")]);
    let room = Link::new(mine, [5; 16], true, Vec::new(), Servers::Test(vec![place])).unwrap();
    let mut all = [0; 64];
    let (long, from) = server.recv_from(&mut all).unwrap();
    let says = |place: &str| {
        let answer = stun::tests::says(&all[..long], place.parse().unwrap());
        server.send_to(&answer, from).unwrap();
    };
    let seen = || room.0.lock().seen;
    // Somebody else answers, who was not asked.
    let other = UdpSocket::bind("127.0.0.1:0").unwrap();
    let answer = stun::tests::says(&all[..long], "203.0.113.9:30000".parse().unwrap());
    other.send_to(&answer, from).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(seen(), None);
    says("203.0.113.9:40000");
    until(seen);
    says("203.0.113.9:50000");
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(seen(), Some("203.0.113.9:40000".parse().unwrap()));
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
    // Nor is it an excuse that one stands, before there is a game.
    for link in &links {
        link.0.lock().flow.other_turn = 1;
    }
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

#[test]
fn buttons_are_only_told_by_who_is_ready() {
    let game = tiny::gba();
    let offers = [0, 1].map(|n| offer(&game, noise(3 * PART + n), &[(&game, "here")]));
    let links = two(offers, narrow_way);
    until(|| (links[1].phase() == Phase::Swaps(0)).then_some(()));
    // The room is ready and stops at once, and this one was not told yet how late buttons are felt.
    let mut state = links[1].0.lock();
    let said = state.number;
    let keys = Keys {
        turn: 1,
        ..Keys::default()
    };
    links[1].0.take_keys(&mut state, keys);
    assert_eq!((state.number, state.flow.other_turn), (said, 1));
}

#[test]
fn the_clock_goes_on_while_a_room_waits() {
    let game = tiny::gba();
    let long = Duration::from_millis(700);
    let links = two(
        [0, 1].map(|_| offer(&game, Vec::new(), &[(&game, "here")])),
        |place| {
            std::thread::sleep(long);
            place
        },
    );
    let clocks = [0, 1].map(|n| deal(&links[n]).clock);
    assert_eq!(clocks[0], clocks[1]);
    let waited = clocks[0] - offer(&game, Vec::new(), &[]).clock;
    assert!(waited >= long.as_millis() as i64, "{waited}");
}

#[test]
fn all_addresses_are_found_also_when_nothing_leads_out() {
    let all = all_here(&[]);
    assert!(!all.iter().any(|ip| ip.is_loopback() || ip.is_multicast()));
    assert!(all.iter().enumerate().all(|(n, ip)| !all[..n].contains(ip)));
    // Which ways there are is up to the computer.
    for way in WAYS {
        assert!(here(way.into()).is_none_or(|ip| all.contains(&ip)));
    }
}

#[test]
fn every_address_is_in_the_code() {
    let game = tiny::gba();
    let mine = offer(&game, Vec::new(), &[(&game, "here")]);
    let room = Link::new(mine, [5; 16], true, Vec::new(), Servers::Test(Vec::new())).unwrap();
    waits(&room);
    let own = |n: u8| SocketAddrV4::new(Ipv4Addr::new(10, 0, 0, n), 4000);
    let code = |seen, here: Vec<_>| {
        let mut state = room.0.lock();
        (state.seen, state.here) = (seen, here);
        room.0.show_code(&mut state);
        drop(state);
        match Code::find(&waits(&room)) {
            Some(Code::Invitation { places, .. }) => places,
            _ => panic!("no invitation"),
        }
    };
    assert_eq!(code(None, vec![own(1), own(2)]), [own(1), own(2)]);
    // Where others see it comes first, and nothing is there twice.
    let places = code(Some(own(2)), vec![own(1), own(2), own(3)]);
    assert_eq!(places, [own(2), own(1), own(3)]);
    assert_eq!(code(Some(own(0)), (1..20).map(own).collect()).len(), 6);
}

#[test]
fn the_last_time_they_are_compared_counts_too() {
    for leaves in [false, true] {
        let links = same_game(|place| place);
        links.iter().for_each(|l| drop(deal(l)));
        // One is at the picture before the other is.
        links[0].mark(60, 1);
        links[0].stand(true);
        until(|| (links[0].0.lock().flow.other_saw == 1).then_some(()));
        assert!(!links[0].settled());
        until(|| links[1].0.lock().flow.other_mark);
        if leaves {
            links[0].leaves();
            assert_eq!(until(|| links[1].ends()), End::Left);
        }
        links[1].mark(60, 2);
        assert_eq!(links[1].ends(), Some(End::Apart));
        if !leaves {
            assert_eq!(until(|| links[0].ends()), End::Apart);
        }
    }
    let links = same_game(|place| place);
    links.iter().for_each(|l| drop(deal(l)));
    links[0].mark(60, 1);
    links[0].stand(true);
    links[1].mark(60, 1);
    until(|| links[0].settled().then_some(()));
    assert_eq!(links[0].ends(), None);
}

#[test]
fn what_cannot_be_ends_it() {
    let says = |at, needs, saw| Keys {
        turn: 7,
        saw,
        at,
        needs,
        down: vec![1; 9],
        ..Keys::default()
    };
    let from = |first, keys| Keys { first, ..keys };
    let before = Keys {
        turn: 5,
        ..says(2, 2, 1)
    };
    // What it says first, if anything, and then what cannot be.
    let good = says(2, 2, 1);
    for (first, then) in [
        // More than there is.
        (None, says(3, 3, 1)),
        (None, says(0, 3, 1)),
        (None, says(2, 1, 1)),
        (None, says(2, 2, 2)),
        // None for the first picture.
        (None, from(1, says(0, 0, 0))),
        // More than it can have given by now.
        (
            None,
            Keys {
                down: vec![1; AHEAD as usize + 1],
                ..says(0, 0, 0)
            },
        ),
        // Back again.
        (Some(&good), says(1, 2, 1)),
        (Some(&good), says(1, 1, 1)),
        (Some(&good), says(2, 2, 0)),
        (Some(&good), before),
    ] {
        let links = same_game(|place| place);
        links.iter().for_each(|l| drop(deal(l)));
        links[0].put(1);
        links[0].put(1);
        links[0].stand(true);
        let mut state = links[0].0.lock();
        if let Some(first) = first {
            links[0].0.take_keys(&mut state, first.clone());
            assert_eq!((state.flow.other_at, state.flow.theirs.len()), (2, 9));
        }
        assert!(!state.is_over());
        let kept = state.flow.theirs.len();
        links[0].0.take_keys(&mut state, then);
        assert_eq!(state.phase, Phase::Ends(End::Version));
        assert_eq!(state.flow.theirs.len(), kept);
    }
}

#[test]
fn what_cannot_be_agreed_on_ends_it() {
    let game = tiny::gba();
    let has = PART * 3;
    let links = || {
        let offers = [0, 1].map(|n| offer(&game, noise(has + n), &[(&game, "here")]));
        let links = two(offers, narrow_way);
        until(|| (links[1].phase() == Phase::Swaps(0)).then_some(()));
        links
    };
    let meet = |links: &[Link; 2], change: &dyn Fn(&mut Meet)| {
        let mut state = links[1].0.lock();
        let mut meet = state.met.as_ref().unwrap().meet.clone();
        change(&mut meet);
        links[1].0.meet(&mut state, meet);
        (
            state.phase.clone(),
            state.other_has,
            state.delay,
            state.moved,
        )
    };
    let bad: [&dyn Fn(&mut Meet); 3] = [&|m| m.delay = 255, &|m| m.delay = 1, &|m| m.has = 5];
    for change in bad {
        let links = links();
        assert_eq!(meet(&links, change).0, Phase::Ends(End::Version));
    }
    // No save, which is known as if there was one.
    let empty = links();
    let none = |sum| {
        let mut state = empty[1].0.lock();
        let mut meet = state.met.take().unwrap().meet;
        (meet.size, meet.sum) = (0, sum);
        empty[1].0.meet(&mut state, meet);
        state.phase.clone()
    };
    assert!(matches!(none(sum(&[])), Phase::Swaps(_)));
    assert_eq!(none([1; 8]), Phase::Ends(End::Version));
    let links = links();
    let (_, has, _, moved) = meet(&links, &|m| m.has = 1);
    assert_eq!(has, 1);
    // To say less and then the same again is not to get further.
    assert_eq!(meet(&links, &|m| m.has = 0).1, 1);
    assert_eq!(meet(&links, &|m| m.has = 1).3, moved);
    assert_eq!(meet(&links, &|m| m.delay = 3).2, 3);
    assert_eq!(meet(&links, &|m| m.delay = 4).2, 3);
}

#[test]
fn there_is_no_picture_after_the_last() {
    let links = same_game(|place| place);
    links.iter().for_each(|l| drop(deal(l)));
    let mut state = links[0].0.lock();
    state.flow.theirs_first = u32::MAX - 1;
    let keys = Keys {
        first: u32::MAX - 1,
        down: vec![1; 3],
        ..Keys::default()
    };
    links[0].0.take_keys(&mut state, keys);
    assert_eq!(state.phase, Phase::Ends(End::Version));
}

#[test]
fn a_game_that_hangs_is_not_waited_for_for_ever() {
    let links = same_game(|place| place);
    let [mut a, mut b] = ones(&links);
    for _ in 0..20 {
        a.goes();
        b.goes();
        std::thread::sleep(Duration::from_millis(2));
    }
    // Both links speak all the time, and that is not enough. Where the other one got to is heard a little later.
    std::thread::sleep(Duration::from_millis(1200));
    {
        let state = links[0].0.lock();
        assert!(state.heard.unwrap().1.elapsed() < Duration::from_millis(400));
        assert!(state.moved.elapsed() > Duration::from_millis(500));
    }
    // Whoever stands may do so for as long as they like, once both are at the same picture.
    b.stand(true);
    until(|| links[0].friend().stands.then_some(()));
    let began = Instant::now();
    while began.elapsed() < Duration::from_millis(400) {
        a.goes();
        b.goes();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(a.at, b.at);
    for link in &links {
        link.0.lock().moved -= STUCK * 2;
    }
    std::thread::sleep(Duration::from_millis(200));
    assert!(links.iter().all(|l| l.ends().is_none()));
    b.stand(false);
    until(|| (!links[0].friend().stands).then_some(()));
    links[0].0.lock().moved -= STUCK * 2;
    for link in &links {
        assert_eq!(until(|| link.ends()), End::Gone);
    }
}

#[test]
fn a_save_that_is_too_large_is_not_offered() {
    let game = tiny::gba();
    let opens = |long| {
        // Packed it is small.
        let offer = offer(&game, vec![0; long], &[(&game, "here")]);
        Link::new(offer, [5; 16], true, Vec::new(), Servers::Test(Vec::new())).is_ok()
    };
    assert!(opens(LARGEST));
    assert!(!opens(LARGEST + 1));
}

#[test]
fn to_stand_does_not_hide_a_game_that_hangs() {
    for compares in [false, true] {
        let links = same_game(|place| place);
        let [mut a, b] = ones(&links);
        // One gets further, or is to be compared, and the other never gets there.
        match compares {
            true => links[0].mark(60, 1),
            false => {
                b.link.put(1);
                until(|| a.goes().then_some(()));
            }
        }
        a.stand(true);
        until(|| links[1].friend().stands.then_some(()));
        std::thread::sleep(Duration::from_millis(600));
        assert!(links[0].0.lock().moved.elapsed() > Duration::from_millis(300));
        // It may leave when the other one has all that it needs to get there.
        assert_eq!(links[0].settled(), !compares);
        links[0].0.lock().moved -= STUCK;
        for link in &links {
            assert_eq!(until(|| link.ends()), End::Gone);
        }
    }
}
