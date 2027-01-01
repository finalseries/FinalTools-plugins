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
