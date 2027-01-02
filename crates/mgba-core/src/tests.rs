//! With two games of a few instructions that are written here: nobody's game is in this repository.

use super::*;

/// Paints the first point red, counts in its save how often it was switched on, and from then on shows the buttons in the
/// second point and a count in the third. It has its sound at twice the rate that the console begins with.
fn gba() -> Vec<u8> {
    let code: [u32; 21] = [
        0xe3a00301, // mov r0, #0x04000000
        0xe3a01b01, // mov r1, #0x400
        0xe2811003, // add r1, r1, #3
        0xe1c010b0, // strh r1, [r0]
        0xe3a02406, // mov r2, #0x06000000
        0xe3a0301f, // mov r3, #0x1f
        0xe1c230b0, // strh r3, [r2]
        0xe3a0440e, // mov r4, #0x0e000000
        0xe5d45000, // ldrb r5, [r4]
        0xe2855001, // add r5, r5, #1
        0xe5c45000, // strb r5, [r4]
        0xe2807e13, // add r7, r0, #0x130
        0xe3a09901, // mov r9, #0x4000
        0xe2899c02, // add r9, r9, #0x200
        0xe1c098b8, // strh r9, [r0, #0x88]
        0xe1d760b0, // again: ldrh r6, [r7]
        0xe1c260b2, // strh r6, [r2, #2]
        0xe2888001, // add r8, r8, #1
        0xe1c280b4, // strh r8, [r2, #4]
        0xeafffffa, // b again
        0,
    ];
    let mut rom = vec![0; 0x400];
    rom[..4].copy_from_slice(&0xea00_002e_u32.to_le_bytes());
    rom[0xa0..0xa5].copy_from_slice(b"COUNT");
    rom[0xb2] = 0x96;
    for (at, word) in code.iter().enumerate() {
        rom[0xc0 + at * 4..][..4].copy_from_slice(&word.to_le_bytes());
    }
    rom
}

/// Counts in its save how often it was switched on.
fn gb() -> Vec<u8> {
    let mut rom = vec![0; 0x8000];
    rom[0x100..0x104].copy_from_slice(&[0x00, 0xc3, 0x50, 0x01]);
    rom[0x104..0x108].copy_from_slice(&[0xce, 0xed, 0x66, 0x66]);
    // With memory of 8 KB that a battery keeps.
    (rom[0x147], rom[0x149]) = (0x03, 0x02);
    let code = [
        0x3e, 0x0a, 0xea, 0x00, 0x00, // ld a, 10; ld (0), a
        0xfa, 0x00, 0xa0, 0x3c, 0xea, 0x00, 0xa0, // ld a, (0xa000); inc a; ld (0xa000), a
        0x18, 0xfe, // jr itself
    ];
    rom[0x150..][..code.len()].copy_from_slice(&code);
    rom
}

fn point(game: &Game, x: usize) -> u32 {
    game.rows().next().unwrap()[x] & 0xff_ffff
}

#[test]
fn a_game_paints_hears_the_buttons_and_makes_sound() {
    let mut game = Game::open(gba(), &[]).unwrap();
    assert!(game.is_gba());
    assert_eq!(game.size(), (240, 160));
    assert_eq!(game.sound_rate(), 32_768);
    let mut sound = Vec::new();
    for _ in 0..60 {
        game.frame(0);
        game.take_sound(&mut sound);
    }
    assert_eq!(game.rows().count(), 160);
    assert_eq!(point(&game, 0) & 0xff00, 0);
    assert!(point(&game, 0) & 0xff > 240, "{:x}", point(&game, 0));
    // A second of it, at the rate that the game has set.
    let rate = game.sound_rate() as usize;
    assert_eq!(rate, 65_536);
    assert!(sound.len().abs_diff(rate) < rate / 20, "{}", sound.len());

    let up = point(&game, 1);
    game.frame(button::A | button::L);
    game.frame(button::A | button::L);
    assert_ne!(point(&game, 1), up);
    game.frame(0);
    game.frame(0);
    assert_eq!(point(&game, 1), up);
}

#[test]
fn what_a_game_saves_is_there_the_next_time() {
    for (rom, size) in [(gba(), (240, 160)), (gb(), (160, 144))] {
        let mut saved = Vec::new();
        let mut counts = Vec::new();
        for _ in 0..3 {
            let mut game = Game::open(rom.clone(), &saved).unwrap();
            assert_eq!(game.size(), size);
            (0..90).for_each(|_| game.frame(0));
            let there = game.saved();
            saved = game.end();
            assert_eq!(there, saved);
            counts.push(saved[0]);
        }
        assert!(saved.len() >= 0x2000, "{}", saved.len());
        let next = |n: u8| n.wrapping_add(1);
        assert_eq!(counts[1..], [next(counts[0]), next(counts[1])]);
    }
}

#[test]
fn a_moment_is_gone_back_to() {
    let mut game = Game::open(gba(), &[]).unwrap();
    (0..10).for_each(|_| game.frame(0));
    let moment = game.moment().unwrap();
    let go_on = |game: &mut Game| -> Vec<u32> {
        (0..5)
            .map(|_| {
                game.frame(0);
                point(game, 2)
            })
            .collect()
    };
    // A moment does not keep how far the console was within an instruction or two, so two that begin there are compared.
    assert!(game.go_to(&moment, true));
    let first = go_on(&mut game);
    (0..50).for_each(|_| game.frame(button::B));
    assert!(game.go_to(&moment, true));
    assert_eq!(go_on(&mut game), first);
    // Another run of the same game takes it too.
    let mut other = Game::open(gba(), &[]).unwrap();
    assert!(other.go_to(&moment, false));
    assert_eq!(go_on(&mut other), first);
}

#[test]
fn an_older_moment_leaves_the_save_alone() {
    let mut game = Game::open(gba(), &[7; 0x8000]).unwrap();
    (0..60).for_each(|_| game.frame(0));
    let old = game.moment().unwrap();
    drop(game);
    let mut game = Game::open(gba(), &[41; 0x8000]).unwrap();
    (0..60).for_each(|_| game.frame(0));
    assert_eq!(game.saved()[0], 42);
    assert!(game.go_to(&old, false));
    (0..60).for_each(|_| game.frame(0));
    assert_eq!(game.end()[0], 42);

    let mut game = Game::open(gba(), &[41; 0x8000]).unwrap();
    game.frame(0);
    assert!(game.go_to(&old, true));
    assert_eq!(game.end()[0], 8);
}

#[test]
fn what_is_no_game_is_refused() {
    assert!(Game::open(Vec::new(), &[]).is_none());
    assert!(Game::open(vec![0; 100], &[]).is_none());
    assert!(Game::open(vec![0x55; 0x10000], &[]).is_none());
    assert!(Game::open(vec![0; LARGEST + 1], &[]).is_none());
    let mut game = Game::open(gba(), &[]).unwrap();
    game.frame(0);
    assert!(!game.go_to(b"not a moment", true));
    assert!(!game.go_to(&[], true));
    // What was to be heard is still there.
    let mut sound = Vec::new();
    game.take_sound(&mut sound);
    assert!(!sound.is_empty());
    let mut short = game.moment().unwrap();
    short.truncate(1000);
    assert!(!game.go_to(&short, true));
    let mut other = Game::open(gb(), &[]).unwrap();
    (0..60).for_each(|_| other.frame(0));
    let kept = other.saved();
    assert!(!other.go_to(&game.moment().unwrap(), true));
    assert_eq!(other.saved(), kept);
    other.frame(0);
    game.frame(0);
}

#[test]
fn games_run_beside_each_other() {
    let run = || {
        let mut game = Game::open(gba(), &[]).unwrap();
        (0..120).for_each(|_| game.frame(0));
        point(&game, 2)
    };
    let alone = run();
    let beside: Vec<_> = (0..4).map(|_| std::thread::spawn(run)).collect();
    for one in beside {
        assert_eq!(one.join().unwrap(), alone);
    }
}

/// Sends as fast as the cable can, and mixes what comes, the buttons and the line of the screen into one number: a single cycle of
/// difference is to be seen in all that follows.
fn talks() -> Vec<u8> {
    let mut code: Vec<u32> = vec![
        0xe3a00301, 0xe3a01b01, 0xe2811003, 0xe1c010b0,
        0xe3a02406, // the screen on, r2: what is seen
        0xe3a01000, 0xe2807f4d, 0xe1c710b0, // the cable for many
        0xe2807f4a, 0xe2804f48, 0xe3a0aa02, 0xe28aa003, 0xe1c7a0b0, 0xe28ab080, 0xe3a09000,
    ];
    let again = code.len() as i32;
    let to = |from: usize| (again - (from as i32 + 2)) as u32 & 0xff_ffff;
    code.extend([0xe1d710b0, 0xe3110080]); // until it is not busy
    code.push(0x1a00_0000 | to(code.len()));
    code.extend([
        0xe1d030b6, 0xe0888003, // the line
        0xe1d430b0, 0xe08382e8, 0xe5823014, // what the first sent
        0xe1d450b2, 0xe0288805, 0xe5825010, // what the second sent
        0xe1d431b0, 0xe0288383, // the buttons
        0xe1c480ba, // to be sent next
        0xe5828008, 0xe2899001, 0xe582900c, 0xe1a06a09, 0xe0826826, 0xe5868020, // to be seen
        0xe3110004, 0x01c7b0b0, // the first begins the next
    ]);
    code.push(0xea00_0000 | to(code.len()));
    let mut rom = vec![0; 0x400];
    rom[..4].copy_from_slice(&0xea00_002e_u32.to_le_bytes());
    rom[0xa0..0xa4].copy_from_slice(b"TALK");
    rom[0xb2] = 0x96;
    for (at, word) in code.iter().enumerate() {
        rom[0xc0 + at * 4..][..4].copy_from_slice(&word.to_le_bytes());
    }
    rom
}

/// A game of these instructions alone.
fn made(code: &[u32]) -> Game {
    let mut rom = vec![0; 0x400];
    rom[..4].copy_from_slice(&0xea00_002e_u32.to_le_bytes());
    rom[0xa0..0xa4].copy_from_slice(b"MADE");
    rom[0xb2] = 0x96;
    for (at, word) in code.iter().enumerate() {
        rom[0xc0 + at * 4..][..4].copy_from_slice(&word.to_le_bytes());
    }
    Game::open(rom, &[]).unwrap()
}

#[test]
fn neither_of_two_gets_ahead() {
    // Waits for the next picture all the time, as most games do for most of it.
    let waits = || {
        made(&[
            0xe3a00301, 0xe321f0df, 0xe3a01008,
            0xe1c010b4, // the screen tells of each picture
            0xe2802c02, 0xe3a01001, 0xe1c210b0, 0xe1c210b8, 0xe3a03000, // and is heard
            0xe5c03301, 0xe1a00000, 0xe1c210b2, 0xeafffffb, // stands until then, and again
        ])
    };
    // Has a timer that runs out every 256 cycles, so it gets less far each time that it is run.
    let busy = || {
        made(&[
            0xe3a00301, 0xe2800c01, 0xe3a01cff, 0xe1c010b0, 0xe3a01080, 0xe1c010b2, 0xeafffffe,
        ])
    };
    // Copies so much at a time that it takes longer than a picture, and stands meanwhile.
    let copies = || {
        made(&[
            0xe3a00301, 0xe28000d4, 0xe3a01302, 0xe3a02402,
            0xe3a03321, // from where, to where
            0xe5801000, 0xe5802004, 0xe5803008, 0xe1a00000, 0xeafffffa,
        ])
    };
    for (name, games) in [
        ("copies, busy", [copies(), busy()]),
        ("copies, waits", [copies(), waits()]),
        ("waits, copies", [waits(), copies()]),
        ("waits, busy", [waits(), busy()]),
        ("busy, waits", [busy(), waits()]),
        ("waits, waits", [waits(), waits()]),
    ] {
        let mut pair = Pair::new(games, Default::default()).unwrap();
        // As much is to be heard of each picture as there is in one.
        let one = pair.peek(0).sound_rate() as usize * 280_896 / (1 << 24);
        let mut sound = Vec::new();
        for at in 0..300 {
            assert!(pair.frame([0, 0]));
            for which in [0, 1] {
                sound.clear();
                pair.peek(which).take_sound(&mut sound);
                let far = sound.len().abs_diff(one);
                assert!(
                    at < 2 || far < one / 4,
                    "{name}: {which} at {at}: {}",
                    sound.len()
                );
            }
        }
    }
}

fn pair() -> Pair {
    let game = || Game::open(talks(), &[]).unwrap();
    Pair::new([game(), game()], Default::default()).unwrap()
}

/// Other buttons all the time, the same for the same `at`.
fn buttons(at: u32) -> [u16; 2] {
    let some = |n: u32| 1 << ((n.wrapping_mul(0x9e37_79b1) >> 20) % 10);
    [some(at / 5), some(at / 3 + 1000)]
}

#[test]
fn a_cable_goes_the_same_way_each_time() {
    let (mut one, mut two) = (pair(), pair());
    for at in 0..600 {
        assert!(one.frame(buttons(at)) && two.frame(buttons(at)));
        if at % 20 == 0 {
            assert_eq!(one.mark(), two.mark(), "{at}");
        }
    }
    // What came over the cable is what the other sent, at both ends, and neither is nobody's.
    let seen = |game: &Game| [point(game, 8), point(game, 10)];
    let both = [seen(one.peek(0)), seen(one.peek(1))];
    assert_eq!(both[0], both[1]);
    assert!(both[0].iter().all(|p| *p & 0xff_ffff != 0xff_ffff));

    // Another button of one of them is known to both.
    let other = |at| [buttons(at)[0] ^ 1, buttons(at)[1]];
    assert!(one.frame(buttons(600)) && two.frame(other(600)));
    assert!(one.frame(buttons(601)) && two.frame(buttons(601)));
    assert_ne!(one.mark(), two.mark());
    assert_ne!(one.peek(1).pixels, two.peek(1).pixels);
}

#[test]
fn whoever_is_left_goes_on_without_the_cable() {
    for which in [0, 1] {
        let mut pair = pair();
        (0..60).for_each(|at| assert!(pair.frame(buttons(at))));
        let moment = pair.peek(which).moment().unwrap();
        let mut left = pair.part(which);
        (0..60).for_each(|_| left.frame(0));
        // A moment from when the cable was in is good for a game without one.
        assert!(left.go_to(&moment, true));
        (0..60).for_each(|_| left.frame(0));
        let mut alone = Game::open(talks(), &[]).unwrap();
        assert!(alone.go_to(&moment, true));
        (0..60).for_each(|_| alone.frame(0));
        assert_eq!(alone.size(), (240, 160));
    }
}

#[test]
fn each_of_a_pair_keeps_its_own_save() {
    let game = |save| Game::open(gba(), &[save; 0x8000]).unwrap();
    let mut pair = Pair::new([game(10), game(20)], Default::default()).unwrap();
    (0..90).for_each(|_| assert!(pair.frame([0; 2])));
    assert_eq!([0, 1].map(|n| pair.peek(n).saved()[0]), [11, 21]);
    assert_eq!(pair.part(1).end()[0], 21);
}

#[test]
fn only_two_for_the_gba_have_a_cable() {
    let games = [gba(), gb()].map(|rom| Game::open(rom, &[]).unwrap());
    assert!(Pair::new(games, Default::default()).is_none());
}

/// Asks the clock of its cartridge again and again for the date and the time, and shows each half of a byte in a point. It is called as one that has
/// such a clock.
fn clock() -> Vec<u8> {
    let mut code: Vec<u32> = vec![
        0xe3a00301, 0xe3a01b01, 0xe2811003, 0xe1c010b0, // the screen on
        0xe3a04406, // r4: what is seen
        0xe3a00302, 0xe28000c0, // r0: beside the pins
        0xe3a03000,
    ];
    let put = |code: &mut Vec<u32>, at: u32, value: u32| {
        code.extend([0xe3a0_1000 | value, 0xe1c0_10b0 | at]);
    };
    put(&mut code, 8, 1); // they can be read
    let again = code.len() as u32;
    put(&mut code, 6, 7);
    put(&mut code, 4, 1);
    put(&mut code, 4, 5);
    for bit in (0..8).map(|n| 0xa6 >> n & 1) {
        put(&mut code, 4, 4 | bit << 1);
        put(&mut code, 4, 5 | bit << 1);
    }
    put(&mut code, 6, 5);
    for half in 0..14 {
        for bit in 0..4 {
            put(&mut code, 4, 4);
            let to = match bit {
                0 => 0xe183_30a2,
                n => 0xe183_3002 | (n - 1) << 7,
            };
            code.extend([0xe1d0_20b4, 0xe202_2002, to]);
            put(&mut code, 4, 5);
        }
        let at = half * 2;
        code.extend([0xe1c4_30b0 | (at >> 4) << 8 | at & 15, 0xe3a0_3000]);
    }
    let back = again.wrapping_sub(code.len() as u32 + 2) & 0xff_ffff;
    code.push(0xea00_0000 | back);
    let mut rom = vec![0; 0x1000];
    rom[..4].copy_from_slice(&0xea00_003e_u32.to_le_bytes());
    rom[0xac..0xb0].copy_from_slice(b"BPEE");
    rom[0xb2] = 0x96;
    for (at, word) in code.iter().enumerate() {
        rom[0x100 + at * 4..][..4].copy_from_slice(&word.to_le_bytes());
    }
    rom
}

/// The same pair in several time zones, each in a program of its own: what the C library takes for one is the program's.
#[test]
fn a_clock_says_the_same_in_every_time_zone() {
    const ZONE: &str = "MGBA_CORE_ZONE";
    let name = "tests::a_clock_says_the_same_in_every_time_zone";
    let Ok(zone) = std::env::var(ZONE) else {
        for (zone, called) in [("8", "UTC-8"), ("9", "UTC-9"), ("-5", "EST5EDT")] {
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", name])
                .env(ZONE, zone)
                .env("TZ", called)
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&run.stdout);
            assert!(run.status.success() && said.contains("1 passed"), "{said}");
        }
        return;
    };
    // Written eight hours east of Greenwich, when the cartridge said 2027-01-15 16:00:00 and was 2:03:04 behind.
    const LATE: i64 = 7384;
    let mut save = vec![0xff; 0x2_0000];
    save.extend([0x27, 0x01, 0x15, 0x05, 0x16, 0x00, 0x00, 0x40]);
    save.extend((1_800_000_000 + LATE).to_le_bytes());
    let games = [&save[..], &[]].map(|save| Game::open(clock(), save).unwrap());
    let hours: i64 = zone.parse().unwrap();
    assert_eq!(games[0].late() == LATE, hours == 8);
    assert_eq!(games[1].late(), 0);
    // A broken one says nothing.
    let mut broken = save.clone();
    let end = broken.len() - 8;
    broken[end..].copy_from_slice(&i64::MAX.to_le_bytes());
    assert_eq!(Game::open(clock(), &broken).unwrap().late(), 0);
    // It is 2027-01-20 10:00:00 on the wall, wherever that is.
    let wall = 1_800_000_000 + 5 * 86_400 + 2 * 3600 - hours * 3600;
    let clocks = [LATE, 0].map(|late| Clock {
        says: (wall - late) * 1000,
        ahead: hours * 3600,
        late,
    });
    let mut pair = Pair::new(games, clocks).unwrap();
    (0..10).for_each(|_| assert!(pair.frame([0; 2])));
    let says = |game: &Game| -> String {
        let half = |n| (point(game, n) & 0xff) >> 3;
        (0..7)
            .map(|n| format!("{:x}{:x} ", half(n * 2 + 1), half(n * 2)))
            .collect()
    };
    assert_eq!(says(pair.peek(0)), "27 01 20 03 07 56 56 ");
    assert_eq!(says(pair.peek(1)), "27 01 20 03 10 00 00 ");
    // An hour that is left out in one of the zones is there all the same.
    let games = [0, 1].map(|_| Game::open(clock(), &[]).unwrap());
    let clocks = [Clock {
        says: (1_804_989_598 - hours * 3600) * 1000,
        ahead: hours * 3600,
        late: 0,
    }; 2];
    let mut spring = Pair::new(games, clocks).unwrap();
    (0..30).for_each(|_| assert!(spring.frame([0; 2])));
    assert_eq!(says(spring.peek(0)), "27 03 14 00 01 59 58 ");
    (0..270).for_each(|_| assert!(spring.frame([0; 2])));
    assert_eq!(says(spring.peek(1)), "27 03 14 00 02 00 03 ");
    // What the person had set is kept with the save.
    if hours == 8 {
        let save = pair.part(0).end();
        assert_eq!(Game::open(clock(), &save).unwrap().late(), LATE);
    }
}
