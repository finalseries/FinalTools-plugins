//! The sounds, without any that is heard: no test opens an output or a microphone.

use super::*;
use crate::audio::{Devices, Kind};
use crate::board::Place;
use crate::desk::sounds::{samples, For};
use crate::noise;
use crate::sound::{Cue, Sound, Source, Till};
use crate::store::{Device, Out};

/// [`film`], with the row as the place for sounds.
fn mixes<'a>(folder: &Folder, cx: &'a mut TestAppContext) -> (Entity<Desk>, Cx<'a>) {
    let (desk, cx) = open(folder, cx);
    film(&desk, cx);
    cx.simulate_keystrokes("n");
    cx.run_until_parked();
    desk.update(cx, |d, _| assert!(d.sounds.mixes && d.player.timed()));
    (desk, cx)
}

fn noise(desk: &Entity<Desk>, shot: usize, n: usize, cx: Cx) -> Cue {
    desk.update(cx, |d, _| d.board.shot(shot).noises[n].clone())
}

fn count(desk: &Entity<Desk>, cx: Cx) -> usize {
    desk.update(cx, |d, _| {
        d.board.shots.iter().map(|s| s.noises.len()).sum()
    })
}

fn tone(seconds: f32) -> Arc<Sound> {
    Arc::new(Sound::heard("曲子".into(), &samples(seconds)))
}

fn block(desk: &Entity<Desk>, place: Place, cx: Cx) -> Bounds<Pixels> {
    cx.run_until_parked();
    desk.update(cx, |d, _| d.block_of(place))
}

/// Takes something and lets it go so many seconds later.
fn pull(desk: &Entity<Desk>, from: Point<Pixels>, seconds: f32, ends: &str, cx: Cx) {
    let wide = desk.update(cx, |d, _| d.second_wide());
    cx.simulate_mouse_down(from, MouseButton::Left, NONE);
    for n in 1..=8 {
        let at = from + point(px(seconds * wide * n as f32 / 8.), px(0.));
        cx.simulate_mouse_move(at, MouseButton::Left, NONE);
    }
    if !ends.is_empty() {
        cx.simulate_keystrokes(ends);
    }
    let at = from + point(px(seconds * wide), px(0.));
    cx.simulate_mouse_up(at, MouseButton::Left, NONE);
    cx.run_until_parked();
}

/// The film goes on until it stands still.
fn to_the_end(desk: &Entity<Desk>, cx: Cx) {
    desk.update(cx, |d, cx| {
        for _ in 0..500 {
            if !d.player.runs() {
                return;
            }
            let at = d.clock().0 + 0.1;
            if let Some(speaker) = d.speaker() {
                speaker.tells(at);
            }
            d.pass(0.1, cx);
        }
        panic!("it runs on and on");
    });
    cx.run_until_parked();
}

fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 0.03, "{a}, not {b}");
}

#[gpui::test]
fn a_pad_lets_its_noise_land_where_the_film_is(cx: &mut TestAppContext) {
    let folder = Folder::new("pads");
    let (desk, cx) = open(&folder, cx);
    // There is no film yet.
    cx.simulate_keystrokes("n");
    desk.update(cx, |d, _| assert!(!d.sounds.mixes && !d.said.is_empty()));
    film(&desk, cx);
    cx.simulate_keystrokes("n right");
    cx.run_until_parked();
    cx.simulate_keystrokes("5");
    cx.run_until_parked();
    let bell = noise(&desk, 1, 0, cx);
    assert_eq!(
        (&*bell.sound.name, bell.at, bell.till),
        ("门铃", 0., Till::Long)
    );
    // Once more at the same place it is only heard again, and no pen is taken with a key.
    cx.simulate_keystrokes("5 e b");
    assert_eq!(count(&desk, cx), 1);
    desk.update(cx, |d, cx| {
        assert!(d.sounds.mixes);
        d.seek(3.52, cx);
    });
    cx.simulate_keystrokes("1");
    assert_eq!(noise(&desk, 3, 0, cx).at, 0.5);
    // While the film runs the hand is a little late.
    desk.update(cx, |d, cx| d.run_from(4.12, cx));
    cx.simulate_keystrokes("5");
    let again = noise(&desk, 3, 1, cx);
    near(again.at, 1.);
    assert!(Arc::ptr_eq(&again.sound, &bell.sound), "it is there once");
    desk.update(cx, |d, _| assert!(d.player.runs() && d.speaker().is_some()));
    cx.simulate_keystrokes("space ctrl-z ctrl-z ctrl-z");
    assert_eq!(count(&desk, cx), 0);
    // Away with the mode, and the pens are there again.
    cx.simulate_keystrokes("escape");
    desk.update(cx, |d, _| assert!(!d.sounds.mixes && !d.player.timed()));
}

#[gpui::test]
fn a_noise_is_dragged_to_another_shot_and_ends_with_one(cx: &mut TestAppContext) {
    let folder = Folder::new("blocks");
    let (desk, cx) = mixes(&folder, cx);
    desk.update(cx, |d, cx| d.add_noise(&tone(0.5), Some(0.2), cx));
    let mine = |shot| Place::Noise(shot, 0);
    let at = block(&desk, mine(0), cx).center();
    // Not far enough from the first shot, then into the second.
    pull(&desk, at, 0.3, "", cx);
    near(noise(&desk, 0, 0, cx).at, 0.5);
    let at = block(&desk, mine(0), cx).center();
    pull(&desk, at, 1.7, "", cx);
    assert_eq!(count(&desk, cx), 1);
    // Between two shots there is a little room.
    near(noise(&desk, 1, 0, cx).at, 1.12);
    // Near to where a shot begins it is pulled there, and the film goes back to it after it was heard.
    let at = block(&desk, mine(1), cx).center();
    pull(&desk, at, 0.83, "", cx);
    assert_eq!(noise(&desk, 3, 0, cx).at, 0.);
    desk.update(cx, |d, _| assert!(d.player.runs() && d.hears_part()));
    to_the_end(&desk, cx);
    desk.update(cx, |d, _| assert_eq!(d.now(), (3, 3.)));
    // As it was with the key that stops, and one step back.
    let at = block(&desk, mine(3), cx).center();
    pull(&desk, at, -2., "escape", cx);
    assert_eq!(noise(&desk, 3, 0, cx).at, 0.);
    cx.simulate_keystrokes("ctrl-z");
    near(noise(&desk, 1, 0, cx).at, 1.12);
    // Its end goes to the end of the shot, and stays there when that is longer.
    let end = |shot, cx: Cx| {
        let at = block(&desk, mine(shot), cx);
        point(at.right() - px(1.), at.center().y)
    };
    let at = end(1, cx);
    pull(&desk, at, 0.35, "", cx);
    let to = |cx: Cx| desk.update(cx, |d, _| d.spans()[0].to);
    desk.update(cx, |d, _| {
        let till = d.board.shot(1).noises[0].till;
        assert_eq!(till, Till::Shot(d.board.shot(1).id));
        assert_ne!(d.board.shot(1).id, 0);
    });
    assert_eq!(to(cx), 3.);
    desk.update(cx, |d, cx| {
        d.board.shot_mut(1).time = 40;
        d.changed(cx);
    });
    assert_eq!(to(cx), 5.);
    let at = end(1, cx);
    pull(&desk, at, 9., "", cx);
    assert_eq!((noise(&desk, 1, 0, cx).till, to(cx)), (Till::End, 8.));
    let at = end(1, cx);
    pull(&desk, at, -5., "", cx);
    let till = noise(&desk, 1, 0, cx);
    assert_eq!(till.till, Till::Long);
    near(till.long, 1.32);
}

#[gpui::test]
fn the_music_comes_in_later_or_without_its_beginning(cx: &mut TestAppContext) {
    let folder = Folder::new("music");
    let (desk, cx) = open(&folder, cx);
    film(&desk, cx);
    desk.update(cx, |d, cx| d.got_sound(tone(20.), For::Music, cx));
    let music = |cx: Cx| {
        cx.run_until_parked();
        desk.update(cx, |d, _| {
            assert!(d.sounds.mixes);
            let music = d.board.music.clone().unwrap();
            (music.at, music.skip, d.spans()[0].to)
        })
    };
    assert_eq!(music(cx), (0., 0., 6.));
    let at = |cx: Cx| block(&desk, Place::Music, cx).center();
    let from = at(cx);
    pull(&desk, from, -1.5, "", cx);
    near(music(cx).1, 1.5);
    let from = at(cx);
    pull(&desk, from, 1.45, "", cx);
    assert_eq!(music(cx).1, 0., "near to its beginning it is all there");
    let from = at(cx);
    pull(&desk, from, 0.95, "", cx);
    assert_eq!(music(cx), (1., 0., 6.), "with the second shot");
    // By its beginning it comes in later, and is where it was in itself.
    let left = |cx: Cx| {
        let at = block(&desk, Place::Music, cx);
        point(at.left() + px(1.), at.center().y)
    };
    let from = left(cx);
    pull(&desk, from, 1.4, "", cx);
    let (at, skip, to) = music(cx);
    near(at, 2.4);
    near(skip, 1.4);
    assert_eq!(to, 6.);
    let from = left(cx);
    pull(&desk, from, -3., "", cx);
    assert_eq!(music(cx).0, 1.);
    near(music(cx).1, 0.);
}

#[gpui::test]
fn a_line_is_spoken_and_its_shot_becomes_as_long(cx: &mut TestAppContext) {
    let folder = Folder::new("voice");
    let (desk, cx) = open(&folder, cx);
    film(&desk, cx);
    let line = |shot: usize, cx: Cx| {
        cx.run_until_parked();
        desk.update(cx, |d, _| {
            let shot = d.board.shot(shot);
            let line = shot.line.as_ref();
            (line.map(|l| l.sound.seconds()), shot.time)
        })
    };
    // Nobody has said how long this one is.
    desk.update(cx, |d, cx| {
        d.go(
            Slot {
                shot: 1,
                last: false,
            },
            cx,
        )
    });
    cx.simulate_keystrokes("m");
    cx.run_until_parked();
    desk.update(cx, |d, _| {
        assert_eq!((d.card, d.taken()), (Some(Card::Voice), None));
        d.ear().hears(&vec![0.; 44100]);
        d.ear().hears(&samples(2.3));
        near(d.taken().unwrap().0, 3.3);
    });
    cx.simulate_keystrokes("m");
    let (seconds, time) = line(1, cx);
    // The quiet before it is no part of it.
    near(seconds.unwrap(), 2.38);
    assert_eq!(time, 25);
    // This one is a second long, which is too short, but somebody has said so.
    desk.update(cx, |d, cx| d.go(Slot::default(), cx));
    let mic = opener(&desk, "voice", cx);
    click(mic, cx);
    desk.update(cx, |d, cx| {
        assert_eq!(d.card, Some(Card::Voice));
        d.record_line(cx);
        d.ear().hears(&samples(1.8));
    });
    click(mic, cx);
    assert_eq!(line(0, cx).1, 10);
    desk.update(cx, |d, cx| {
        assert_eq!(d.card, Some(Card::Voice));
        d.fit_line(0, cx);
    });
    assert_eq!(line(0, cx).1, 20);
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(line(0, cx).1, 10);
    // One that is stopped leaves the old one, and so does one in which nothing is heard.
    for (key, quiet) in [("escape", false), ("m", true)] {
        cx.simulate_keystrokes("m");
        desk.update(cx, |d, _| {
            let heard = if quiet { vec![0.; 44100] } else { samples(1.) };
            d.ear().hears(&heard);
        });
        cx.simulate_keystrokes(key);
        near(line(0, cx).0.unwrap(), 1.8);
        desk.update(cx, |d, _| {
            assert!(d.sounds.take.is_none() && !d.said.is_empty())
        });
    }
    // There is no microphone.
    cx.simulate_keystrokes("m");
    desk.update(cx, |d, cx| {
        d.ear().goes_deaf("没有找到麦克风");
        d.listen(cx);
        assert!(d.sounds.take.is_none() && d.said.contains("麦克风"));
    });
    // It is pulled out while somebody speaks: what was said before is kept.
    cx.simulate_keystrokes("m");
    desk.update(cx, |d, cx| {
        d.ear().hears(&samples(1.2));
        d.ear().goes_deaf("麦克风断开了");
        d.listen(cx);
        assert!(d.sounds.take.is_none() && d.said.contains("断开"));
    });
    near(line(0, cx).0.unwrap(), 1.2);
    // What is spoken belongs to its shot, wherever somebody goes meanwhile, and to none that comes in its place.
    cx.simulate_keystrokes("m");
    desk.update(cx, |d, _| d.ear().hears(&samples(3.)));
    cx.simulate_keystrokes("right ctrl-delete");
    near(line(0, cx).0.unwrap(), 3.);
    desk.update(cx, |d, _| assert_eq!(d.board.used(), 3));
}

#[gpui::test]
fn a_noise_that_is_made_to_the_film_lands_where_it_was_made(cx: &mut TestAppContext) {
    let folder = Folder::new("foley");
    let (desk, cx) = mixes(&folder, cx);
    desk.update(cx, |d, cx| {
        d.seek(1.5, cx);
        d.record_noise(cx);
        // The film waits for the microphone.
        d.listen(cx);
        assert!(!d.player.runs());
        d.ear().hears(&vec![0.; 4410]);
        d.listen(cx);
        assert!(d.player.runs() && d.speaker().is_none(), "and is quiet");
        d.ear().hears(&vec![0.; 44100 / 2]);
        d.ear().hears(&samples(0.4));
        assert!(d.end_take(true, cx).is_some());
        assert!(!d.player.runs());
    });
    // A tenth of a second was over before the film began, and a little quiet is left before it.
    let noise = noise(&desk, 1, 0, cx);
    near(noise.at, 0.9);
    assert_eq!(noise.sound.name, "录音 1");
    // It has a pad of its own from now on.
    desk.update(cx, |d, _| assert_eq!(d.pads()[8], "录音 1"));
    cx.simulate_keystrokes("home 9");
    assert_eq!(count(&desk, cx), 2);
    // The film is over, and so is what is made to it.
    desk.update(cx, |d, cx| {
        d.seek(5.8, cx);
        d.record_noise(cx);
        d.ear().hears(&samples(0.2));
        d.listen(cx);
    });
    cx.run_until_parked();
    to_the_end(&desk, cx);
    desk.update(cx, |d, _| assert!(d.sounds.take.is_none()));
    assert_eq!(count(&desk, cx), 3);
}

#[gpui::test]
fn a_recording_has_its_name_in_the_file_and_is_read_in_the_language(cx: &mut TestAppContext) {
    lang::with(lang::Lang::En, || {
        let folder = Folder::new("recording");
        let (desk, cx) = mixes(&folder, cx);
        for at in [1.5, 2.5] {
            desk.update(cx, |d, cx| {
                d.seek(at, cx);
                d.record_noise(cx);
                d.listen(cx);
                d.ear().hears(&samples(0.4));
                assert!(d.end_take(true, cx).is_some());
            });
        }
        cx.simulate_keystrokes("m");
        desk.update(cx, |d, cx| {
            d.ear().hears(&samples(0.4));
            d.end_take(true, cx);
            let all = d.board.sounds();
            let names: Vec<_> = all.iter().map(|s| &*s.name).collect();
            for name in ["录音", "录音 1", "录音 2"] {
                assert!(names.contains(&name), "{names:?}");
            }
            assert_eq!(d.pads()[8..], ["Recording 1", "Recording 2"]);
        });
        desk.update(cx, |d, _| {
            lang::with(lang::Lang::Zh, || {
                assert_eq!(d.pads()[8..], ["录音 1", "录音 2"]);
            });
        });
    });
}

#[gpui::test]
fn the_picture_goes_with_the_sound(cx: &mut TestAppContext) {
    let folder = Folder::new("step");
    let (desk, cx) = mixes(&folder, cx);
    desk.update(cx, |d, cx| {
        d.add_noise(&tone(3.), Some(0.), cx);
        d.run_from(0., cx);
        // The output is not open yet.
        d.pass(0.05, cx);
        assert_eq!(d.now().1, 0.);
        d.speaker().unwrap().tells(0.02);
        d.pass(0.05, cx);
        assert!(d.now().1 < 0.06);
        // Far apart it jumps, and a little it goes there by and by, but never back.
        d.speaker().unwrap().tells(1.5);
        d.pass(0.05, cx);
        near(d.now().1, 1.5);
        d.speaker().unwrap().tells(1.45);
        let before = d.now().1;
        d.pass(0.01, cx);
        assert!(d.now().1 >= before && d.now().1 < before + 0.02);
        // Another place is heard from there, and another board at once.
        d.seek(0.5, cx);
        assert!(d.speaker().unwrap().second().is_none());
        let old = d.speaker().unwrap().mix();
        d.remove_cue(Place::Noise(0, 0), cx);
        let new = d.speaker().unwrap().mix();
        assert!(!old.is_quiet() && new.is_quiet());
        d.pause(cx);
        assert!(d.speaker().is_none());
    });
}

#[gpui::test]
fn a_card_says_what_can_be_done_with_a_sound(cx: &mut TestAppContext) {
    let folder = Folder::new("knobs");
    let (desk, cx) = mixes(&folder, cx);
    let mine = Place::Noise(1, 0);
    desk.update(cx, |d, cx| d.add_noise(&tone(1.), Some(1.5), cx));
    let at = block(&desk, mine, cx).center();
    click(at, cx);
    desk.update(cx, |d, _| {
        assert_eq!(d.card, Some(Card::Sound(mine)));
        assert_eq!(d.now(), (1, 1.5));
    });
    // Its volume, in one step.
    let track = desk.update(cx, |d, _| d.spots.borrow()["volume"]);
    let from = point(track.left() + px(10.), track.center().y);
    cx.simulate_mouse_down(from, MouseButton::Left, NONE);
    for x in [30., 60., track.size.width.into()] {
        let to = point(track.left() + px(x), track.center().y);
        cx.simulate_mouse_move(to, MouseButton::Left, NONE);
    }
    cx.simulate_mouse_up(track.center(), MouseButton::Left, NONE);
    cx.run_until_parked();
    let loud = |cx: Cx| noise(&desk, 1, 0, cx).loud;
    assert_eq!(loud(cx), 1.);
    desk.update(cx, |d, cx| {
        assert_eq!(d.card, Some(Card::Sound(mine)));
        d.pause(cx);
    });
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(loud(cx), 0.7);
    // One that is stopped is no step.
    cx.simulate_mouse_down(from, MouseButton::Left, NONE);
    cx.simulate_keystrokes("escape");
    cx.simulate_mouse_up(from, MouseButton::Left, NONE);
    assert_eq!(loud(cx), 0.7);
    desk.update(cx, |d, cx| {
        assert_eq!(d.history.can(), (true, true));
        d.card = None;
        cx.notify();
    });
    cx.run_until_parked();
    // The same press closes the card, and another one opens it again.
    click(at, cx);
    click(at, cx);
    desk.update(cx, |d, _| assert_eq!(d.card, None));
    click(at, cx);
    cx.simulate_keystrokes("delete");
    assert_eq!(count(&desk, cx), 0);
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(count(&desk, cx), 1);
}

#[gpui::test]
fn a_file_that_is_dropped_becomes_what_is_said_a_noise_or_music(cx: &mut TestAppContext) {
    let folder = Folder::new("drop");
    let (desk, cx) = open(&folder, cx);
    film(&desk, cx);
    let file = folder.0.join("开门.WAV");
    let Source::File { bytes, .. } = &tone(1.2).from else {
        panic!("no file");
    };
    fs::write(&file, bytes).unwrap();
    let paths = ExternalPaths([file.clone()].into_iter().collect());
    let at = in_row(&desk, 1, cx).center();
    desk.update(cx, |d, cx| d.dropped(&paths, at, cx));
    cx.run_until_parked();
    desk.update(cx, |d, _| {
        assert_eq!(d.card, Some(Card::Dropped(at)));
        let (sound, id) = d.sounds.dropped.clone().unwrap();
        assert_eq!((&*sound.name, id), ("开门", d.board.shot(1).id));
        assert!(d.board.sounds().is_empty(), "nobody has said yet");
    });
    cx.simulate_keystrokes("escape n");
    desk.update(cx, |d, cx| d.add_noise(&tone(1.), Some(5.), cx));
    // On a lane it is clear.
    let lane = block(&desk, Place::Noise(3, 0), cx).center().y;
    let shot = in_row(&desk, 3, cx);
    let at = point(shot.left() + px(3.), lane);
    desk.update(cx, |d, cx| d.dropped(&paths, at, cx));
    cx.run_until_parked();
    assert_eq!(&*noise(&desk, 3, 1, cx).sound.name, "开门");
    desk.update(cx, |d, cx| {
        d.pause(cx);
        let below = at + point(px(0.), px(28.));
        d.dropped(&paths, below, cx);
    });
    cx.run_until_parked();
    desk.update(cx, |d, _| assert!(d.board.music.is_some()));
    // And where what is said is, it is said.
    desk.update(cx, |d, cx| {
        d.pause(cx);
        d.set_line(1, tone(0.5), cx);
    });
    let said = block(&desk, Place::Line(1), cx).center().y;
    let count = count(&desk, cx);
    desk.update(cx, |d, cx| d.dropped(&paths, point(at.x, said), cx));
    cx.run_until_parked();
    desk.update(cx, |d, _| {
        let line = d.board.shot(3).line.as_ref().unwrap();
        assert_eq!(&*line.sound.name, "开门");
        let noises: usize = d.board.shots.iter().map(|s| s.noises.len()).sum();
        assert_eq!(noises, count);
    });
    // One that is broken is said, and nothing else.
    fs::write(&file, "no sound").unwrap();
    desk.update(cx, |d, cx| {
        d.pause(cx);
        d.load_sound(&file, For::Line(0), cx);
    });
    cx.run_until_parked();
    desk.update(cx, |d, _| {
        assert!(d.said.contains("打不开"), "{}", d.said);
        assert!(d.board.shot(0).line.is_none());
    });
}

#[gpui::test]
fn nothing_is_lost_when_a_sound_is_moved(cx: &mut TestAppContext) {
    let folder = Folder::new("moved");
    let (desk, cx) = mixes(&folder, cx);
    // The end of the film hides half of it.
    desk.update(cx, |d, cx| d.add_noise(&tone(2.), Some(5.), cx));
    let at = block(&desk, Place::Noise(3, 0), cx);
    near(desk.update(cx, |d, _| d.spans()[0].to), 6.);
    pull(&desk, at.origin + point(px(12.), px(9.)), -4.5, "", cx);
    let all = desk.update(cx, |d, _| d.spans());
    assert!(
        all[0].from < 3. && all[0].place != Place::Noise(3, 0),
        "{:?}",
        all[0]
    );
    near(all[0].cue.long, 2.);
    // Of a short piece of music the beginning is still left out.
    desk.update(cx, |d, cx| {
        d.pause(cx);
        d.got_sound(tone(2.), For::Music, cx);
        d.edit_cue(Place::Music, cx, |cue| (cue.at, cue.skip) = (1., 1.));
    });
    let at = block(&desk, Place::Music, cx).center();
    pull(&desk, at, 1.3, "", cx);
    let music = desk.update(cx, |d, _| d.board.music.clone().unwrap());
    assert!(music.at > 2.);
    near(music.skip, 1.);
}

#[gpui::test]
fn a_noise_goes_on_to_end_with_the_shot_it_is_moved_to(cx: &mut TestAppContext) {
    let folder = Folder::new("ends");
    let (desk, cx) = mixes(&folder, cx);
    desk.update(cx, |d, cx| {
        d.add_noise(&tone(0.5), Some(0.5), cx);
        let id = d.board.id(0);
        d.edit_cue(Place::Noise(0, 0), cx, |cue| cue.till = Till::Shot(id));
    });
    let at = block(&desk, Place::Noise(0, 0), cx).center();
    // It ends within a hair of the end of the second shot.
    let (wide, gap) = desk.update(cx, |d, _| {
        let segs = d.segs();
        (d.second_wide(), segs[1].x - segs[0].x - segs[0].w)
    });
    pull(&desk, at, 2.01 + gap / wide, "", cx);
    desk.update(cx, |d, _| {
        let span = &d.spans()[0];
        assert_eq!(span.cue.till, Till::Shot(d.board.shot(1).id), "{span:?}");
        assert_eq!(span.to, 3.);
    });
}

#[gpui::test]
fn a_line_finds_its_shot_when_others_came_before_it(cx: &mut TestAppContext) {
    let folder = Folder::new("finds");
    let (desk, cx) = open(&folder, cx);
    film(&desk, cx);
    let file = folder.0.join("a.wav");
    let Source::File { bytes, .. } = &tone(0.5).from else {
        panic!("no file");
    };
    fs::write(&file, bytes).unwrap();
    desk.update(cx, |d, cx| {
        d.load_sound(&file, For::Line(1), cx);
        d.board.insert(0, Default::default());
    });
    cx.run_until_parked();
    desk.update(cx, |d, _| {
        let lines = d.board.shots.iter().map(|s| s.line.is_some());
        assert_eq!(lines.collect::<Vec<_>>()[..3], [false, false, true]);
    });
    // One that is gone gets none, and no other does.
    desk.update(cx, |d, cx| {
        d.load_sound(&file, For::Line(1), cx);
        d.board.remove(1);
    });
    cx.run_until_parked();
    desk.update(cx, |d, _| {
        let lines = d.board.shots.iter().filter(|s| s.line.is_some());
        assert_eq!(lines.count(), 1);
        assert!(d.said.contains("不在"), "{}", d.said);
    });
}

#[gpui::test]
fn the_same_file_twice_is_one_pad_and_one_sound(cx: &mut TestAppContext) {
    let folder = Folder::new("twice");
    let (desk, cx) = mixes(&folder, cx);
    desk.update(cx, |d, cx| {
        d.got_sound(tone(0.3), For::Noise(Some(0.2)), cx);
        d.got_sound(tone(0.3), For::Noise(Some(1.4)), cx);
        assert_eq!(d.board.sounds().len(), 1);
        assert_eq!(d.pads().len(), noise::ALL.len() + 1);
    });
}

#[gpui::test]
fn a_noise_that_is_changed_is_found_or_left(cx: &mut TestAppContext) {
    let folder = Folder::new("swap");
    let (desk, cx) = mixes(&folder, cx);
    desk.update(cx, |d, cx| {
        let old = tone(0.3);
        d.add_noise(&old, Some(0.2), cx);
        d.add_noise(&old, Some(0.6), cx);
        d.add_noise(&tone(0.5), Some(1.5), cx);
        let swap = |d: &Desk, n: usize| For::Swap(d.board.shot(0).noises[n].tag);
        // The one before it is gone when the other sound is there. That is known already, and there once.
        let what = swap(d, 1);
        d.remove_cue(Place::Noise(0, 0), cx);
        d.got_sound(tone(0.5), what, cx);
        near(d.board.shot(0).noises[0].sound.seconds(), 0.5);
        assert_eq!(d.board.sounds().len(), 1);
        // The one itself is gone, and what is in its place stays.
        let what = swap(d, 0);
        d.remove_cue(Place::Noise(0, 0), cx);
        d.got_sound(tone(0.8), what, cx);
        assert!(d.said.contains("不在"), "{}", d.said);
        assert_eq!(d.board.sounds().len(), 1);
        near(d.board.sounds()[0].seconds(), 0.5);
    });
}

#[gpui::test]
fn tapped_twice_where_the_film_stands_a_noise_is_there_once(cx: &mut TestAppContext) {
    let folder = Folder::new("once");
    let (desk, cx) = mixes(&folder, cx);
    desk.update(cx, |d, cx| {
        // The shot is too short for where it was, and it is not read yet.
        let sound = Arc::new(Sound::unread(noise::ALL[0].into(), Source::Made, 1.));
        let cue = Cue::noise(sound.clone(), 9.);
        d.board.shot_mut(0).noises = vec![cue];
        d.changed(cx);
        let from = d.spans()[0].from;
        d.seek(from, cx);
        d.press_pad(0, cx);
        assert!(sound.is_read());
        assert!(d.sounds.solo.is_some());
        d.seek(3.5, cx);
        d.press_pad(1, cx);
        assert!(
            d.sounds.solo.is_some(),
            "it is heard while it comes to the board"
        );
    });
    assert_eq!(count(&desk, cx), 2);
}

#[gpui::test]
fn the_sound_that_was_wanted_last_is_the_one(cx: &mut TestAppContext) {
    let folder = Folder::new("last");
    let (desk, cx) = mixes(&folder, cx);
    let file = |name: &str, seconds: f32| {
        let path = folder.0.join(name);
        let Source::File { bytes, .. } = &tone(seconds).from else {
            panic!("no file");
        };
        fs::write(&path, bytes).unwrap();
        path
    };
    let (a, b) = (file("a.wav", 0.5), file("b.wav", 0.7));
    // Whichever is read first.
    desk.update(cx, |d, cx| {
        d.load_sound(&a, For::Line(0), cx);
        d.load_sound(&b, For::Line(0), cx);
        d.load_sound(&a, For::Music, cx);
        d.load_sound(&b, For::Music, cx);
        d.load_sound(&a, For::Line(1), cx);
        d.set_line(1, tone(1.), cx);
    });
    cx.run_until_parked();
    desk.update(cx, |d, _| {
        let line = |n: usize| d.board.shot(n).line.as_ref().unwrap().sound.name.clone();
        assert_eq!((&*line(0), &*line(1)), ("b", "曲子"));
        assert_eq!(d.board.music.as_ref().unwrap().sound.name, "b");
    });
    // A noise finds its shot, too. What was read for another board says nothing here.
    desk.update(cx, |d, cx| {
        d.pause(cx);
        d.load_sound(&a, For::Noise(Some(1.4)), cx);
        d.board.shot_mut(0).time = 20;
    });
    cx.run_until_parked();
    near(noise(&desk, 1, 0, cx).at, 0.4);
    let bad = folder.0.join("c.wav");
    fs::write(&bad, "no sound").unwrap();
    desk.update(cx, |d, cx| {
        d.load_sound(&bad, For::Music, cx);
        d.begin_new(cx);
        d.say("新的", cx);
    });
    cx.run_until_parked();
    desk.update(cx, |d, _| assert_eq!(&*d.said, "新的"));
}

#[gpui::test]
fn noises_over_each_other_are_taken_one_after_the_other(cx: &mut TestAppContext) {
    let folder = Folder::new("over");
    let (desk, cx) = mixes(&folder, cx);
    desk.update(cx, |d, cx| {
        let noises = (1..=6).map(|n| Cue::noise(tone(0.5 + n as f32 / 100.), 0.2));
        d.board.shot_mut(0).noises = noises.collect();
        d.changed(cx);
        let more: Vec<_> = d.spans().iter().map(|s| s.more).collect();
        assert_eq!(more, [0, 0, 0, 2, 2, 2]);
    });
    let at = block(&desk, Place::Noise(0, 5), cx).center();
    let mut taken = Vec::new();
    for _ in 0..4 {
        click(at, cx);
        cx.run_until_parked();
        desk.update(cx, |d, _| match d.card {
            Some(Card::Sound(Place::Noise(0, n))) => taken.push(n),
            other => panic!("{other:?}"),
        });
    }
    assert_eq!(taken, [5, 3, 4, 5]);
    // The one that is chosen is the one that is dragged.
    click(at, cx);
    pull(&desk, at, 0.2, "", cx);
    let ats: Vec<_> = (0..6).map(|n| noise(&desk, 0, n, cx).at).collect();
    assert!(ats[3] > 0.3, "{ats:?}");
    assert_eq!(ats.iter().filter(|at| **at == 0.2).count(), 5);
}

#[gpui::test]
fn music_that_is_short_already_is_not_made_longer(cx: &mut TestAppContext) {
    let folder = Folder::new("short");
    let (desk, cx) = mixes(&folder, cx);
    desk.update(cx, |d, cx| {
        d.got_sound(tone(20.), For::Music, cx);
        d.edit_cue(Place::Music, cx, |cue| {
            (cue.at, cue.skip, cue.till, cue.long) = (4.5, 4.5, Till::Long, 0.25);
        });
    });
    let at = block(&desk, Place::Music, cx);
    let from = point(at.left() + px(1.), at.center().y);
    pull(&desk, from, 0.3, "", cx);
    desk.update(cx, |d, _| {
        let span = &d.spans()[0];
        assert!(span.from >= 4.5, "{span:?}");
        near(span.to, 4.75);
    });
}

#[gpui::test]
fn music_whose_shot_is_gone_keeps_its_end(cx: &mut TestAppContext) {
    let folder = Folder::new("gone");
    let (desk, cx) = mixes(&folder, cx);
    desk.update(cx, |d, cx| {
        d.got_sound(tone(20.), For::Music, cx);
        d.edit_cue(Place::Music, cx, |cue| {
            (cue.till, cue.long) = (Till::Shot(u32::MAX), 4.);
        });
    });
    let at = block(&desk, Place::Music, cx);
    let from = point(at.left() + px(1.), at.center().y);
    pull(&desk, from, 1.4, "", cx);
    desk.update(cx, |d, _| {
        let span = &d.spans()[0];
        assert!(span.from > 1.);
        near(span.to, 4.);
    });
}

#[gpui::test]
fn a_shot_has_no_more_noises_than_are_saved(cx: &mut TestAppContext) {
    let folder = Folder::new("many");
    let (desk, cx) = mixes(&folder, cx);
    desk.update(cx, |d, cx| {
        let cue = Cue::noise(tone(0.1), 0.);
        d.board.shot_mut(0).noises = vec![cue; crate::file::NOISES - 1];
        d.changed(cx);
        d.record_noise(cx);
        d.ear().hears(&samples(0.5));
        d.add_noise(&tone(0.3), Some(0.5), cx);
        assert_eq!(d.board.shot(0).noises.len(), crate::file::NOISES);
    });
}

#[gpui::test]
fn a_shot_that_is_made_to_fit_does(cx: &mut TestAppContext) {
    let folder = Folder::new("fit");
    let (desk, cx) = mixes(&folder, cx);
    desk.update(cx, |d, cx| {
        d.set_line(0, tone(2.), cx);
        // It began later when the shot was longer.
        d.edit_cue(Place::Line(0), cx, |cue| cue.at = 1.5);
        d.board.shot_mut(0).time = 10;
        assert!(crate::cues::over(&d.board, 0).is_some());
        d.fit_line(0, cx);
        assert_eq!(crate::cues::over(&d.board, 0), None);
        assert_eq!(d.board.shot(0).time, 30);
    });
}

#[gpui::test]
fn sounds_are_there_when_the_board_is_opened_again(cx: &mut TestAppContext) {
    let folder = Folder::new("again");
    let (desk, cx) = mixes(&folder, cx);
    cx.simulate_keystrokes("1");
    desk.update(cx, |d, cx| {
        d.set_line(1, tone(1.5), cx);
        assert!(d.keep_now(cx));
    });
    let mut other = cx.cx.clone();
    let (again, cx) = open(&folder, &mut other);
    cx.run_until_parked();
    again.update(cx, |d, _| {
        let sounds = d.board.sounds();
        assert_eq!(sounds.len(), 2);
        assert!(sounds
            .iter()
            .all(|s| s.is_read() && s.wave().frames() > 44100));
        assert_eq!((d.changes, d.saved), (0, 0));
    });
    // A copy of a shot has the same ones.
    cx.simulate_keystrokes("ctrl-d");
    again.update(cx, |d, _| {
        assert_eq!(d.board.shot(1).noises, d.board.shot(0).noises);
        assert_eq!(d.board.sounds().len(), 2);
    });
}

#[gpui::test]
fn all_of_it_is_louder_and_comes_from_elsewhere(cx: &mut TestAppContext) {
    let folder = Folder::new("loud");
    let (desk, cx) = mixes(&folder, cx);
    desk.update(cx, |d, cx| d.add_noise(&tone(1.), Some(1.5), cx));
    let changes = desk.update(cx, |d, cx| {
        d.run_from(0., cx);
        d.changes
    });
    cx.run_until_parked();
    let spot = |name: &'static str, cx: Cx| desk.update(cx, |d, _| d.spots.borrow()[name]);
    let button = spot("out", cx).center();
    click(button, cx);
    // The film goes on, and is as loud as is said while it is dragged.
    let out = |cx: Cx| desk.update(cx, |d, _| d.speaker().expect("it runs").out());
    desk.update(cx, |d, _| {
        assert!(d.card == Some(Card::Out) && d.player.runs());
        assert!(d.sounds.devices.is_some());
    });
    let track = spot("loudness", cx);
    let at = |part: f32| point(track.left() + track.size.width * part, track.center().y);
    cx.simulate_mouse_down(at(0.9), MouseButton::Left, NONE);
    cx.simulate_mouse_move(at(0.5), MouseButton::Left, NONE);
    assert_eq!(out(cx).loud, 0.5);
    cx.simulate_mouse_up(at(0.5), MouseButton::Left, NONE);
    // One that is stopped is as it was.
    cx.simulate_mouse_down(at(0.1), MouseButton::Left, NONE);
    assert_eq!(out(cx).loud, 0.1);
    cx.simulate_keystrokes("escape");
    cx.simulate_mouse_up(at(0.1), MouseButton::Left, NONE);
    assert_eq!(out(cx).loud, 0.5);

    let device = |id: &str| Device {
        id: id.into(),
        name: format!("耳机 {id}"),
    };
    desk.update(cx, |d, cx| {
        assert_eq!(d.card, Some(Card::Out));
        let kind = |id| Kind {
            all: vec![device(id)],
            usual: Some("音箱".into()),
        };
        d.sounds.devices = Some(Devices {
            outputs: kind("out"),
            mics: kind("mic"),
        });
        cx.notify();
    });
    cx.run_until_parked();
    // Below the track: a line, the outputs, and the microphones. One of the two is open, and the card grows upwards.
    let line = |n: f32, cx: Cx| {
        let track = spot("loudness", cx);
        point(track.left(), track.bottom() + px(17. + 13. + 40. * n + 20.))
    };
    click(line(0., cx), cx);
    // The usual one, and then the one that is there.
    let row = |n: f32, cx: Cx| line(1., cx) + point(px(0.), px(36. * n - 2.));
    click(row(1., cx), cx);
    assert_eq!(out(cx).device, Some("out".into()));
    click(row(0., cx), cx);
    assert_eq!(
        out(cx),
        Out {
            loud: 0.5,
            device: None
        }
    );
    click(line(0., cx), cx);
    click(line(1., cx), cx);
    let below = row(1., cx) + point(px(0.), px(40.));
    click(below, cx);
    desk.update(cx, |d, _| {
        assert_eq!(d.store.mic, Some(device("mic")));
        assert_eq!(d.store.output, None);
        assert_eq!(d.card, Some(Card::Out));
    });
    let track = spot("loudness", cx);

    // Silent, and as loud as before. None of it is a change of the board.
    let mute = track.left() - px(12. + 18.);
    click(point(mute, track.center().y), cx);
    assert_eq!(out(cx).loud, 0.);
    click(point(mute, track.center().y), cx);
    assert_eq!(out(cx).loud, 0.5);
    click(button, cx);
    desk.update(cx, |d, _| {
        assert!(d.card.is_none() && d.changes == changes);
        assert!(d.player.runs() && d.sounds.solo.is_none());
    });
    // It stays so for the next time, also for a sound that is tried.
    let store = Store::new(&folder.0.join("data"));
    assert_eq!((store.loud, store.silent), (0.5, false));
    assert_eq!((store.output, store.mic), (None, Some(device("mic"))));
    desk.update(cx, |d, cx| {
        d.pause(cx);
        d.try_sound(&tone(1.), 1., cx);
        let solo = d.sounds.solo.as_ref().unwrap();
        assert_eq!(solo.speaker.out().loud, 0.5);
    });
    // One that is tried goes on when it becomes louder. When nothing is heard, something is.
    let long = tone(20.);
    desk.update(cx, |d, cx| d.try_sound(&long, 1., cx));
    click(button, cx);
    let track = spot("loudness", cx);
    let at = point(track.left() + track.size.width * 0.8, track.center().y);
    click(at, cx);
    desk.update(cx, |d, _| {
        assert!(d.tries(&long).is_some());
        assert_eq!(d.sounds.solo.as_ref().unwrap().speaker.out().loud, 0.8);
        d.sounds.solo = None;
    });
    click(at, cx);
    desk.update(cx, |d, _| assert!(d.sounds.solo.is_some()));
}

#[gpui::test]
fn it_is_said_when_another_microphone_listens(cx: &mut TestAppContext) {
    let folder = Folder::new("other");
    let (desk, cx) = open(&folder, cx);
    draw(&desk, 0, &WAVE, NONE, cx);
    cx.simulate_keystrokes("m");
    desk.update(cx, |d, cx| {
        d.ear().takes_another();
        d.ear().hears(&samples(0.5));
        d.listen(cx);
        assert!(d.said.contains("没有接上"), "{}", d.said);
        d.said = SharedString::default();
        d.listen(cx);
        assert!(d.said.is_empty() && d.sounds.take.is_some());
    });
}
