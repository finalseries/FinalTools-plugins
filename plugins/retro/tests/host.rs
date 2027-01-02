//! The release program run by FinalTools' own host (`ft-plugin-run`), with its window on the screen for a few seconds. The test
//! puts it there, as FinalTools does under its input row. The game that is played was written for this test.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ft_plugin_guest::core::ui::{Event, Kind};
use ft_plugin_run::host::{Action, Record};
use ft_plugin_run::{build, Run};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    IsWindow, IsWindowVisible, SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_SHOWWINDOW,
};

const SOON: Duration = Duration::from_secs(20);

/// The window that the plug-in says is its panel, and whether it goes back from something and every key is for it.
fn named(action: &Action) -> Option<(HWND, bool, bool)> {
    let Action::Ui(tree) = action else {
        return None;
    };
    match tree.root.kind {
        Kind::Window {
            window,
            height: 592,
            back,
            keys,
            ..
        } => Some((HWND(window as usize as *mut _), back, keys)),
        _ => panic!("{tree:?}"),
    }
}

/// Until it says so again, or has in `before`.
fn told(run: &mut Run, before: &[Action]) -> (HWND, bool, bool) {
    let last = before.iter().rev().find_map(named);
    last.unwrap_or_else(|| named(&run.wait(SOON, |a| named(a).is_some())).unwrap())
}

fn press(run: &mut Run, key: &str) -> Vec<Action> {
    let key = Event::Key {
        key: key.into(),
        ctrl: false,
        alt: false,
        shift: false,
        win: false,
        held: false,
    };
    run.tell(|h| h.event(key))
}

/// A game for the GB that does nothing.
fn game() -> Vec<u8> {
    let mut rom = vec![0; 0x8000];
    rom[0x100..0x104].copy_from_slice(&[0x00, 0xc3, 0x50, 0x01]);
    rom[0x104..0x108].copy_from_slice(&[0xce, 0xed, 0x66, 0x66]);
    rom[0x150..0x152].copy_from_slice(&[0x18, 0xfe]);
    rom
}

/// Where the plug-in finds games by itself: a folder of EmuDeck's, of this test.
fn emudeck() -> PathBuf {
    let own = std::env::temp_dir().join(format!("ft-retro-host-{}", std::process::id()));
    let games = own.join("roms/gb");
    std::fs::create_dir_all(&games).unwrap();
    std::fs::write(games.join("Nothing (World).gb"), game()).unwrap();
    std::fs::create_dir_all(own.join("EmuDeck")).unwrap();
    let settings = format!("$romsPath=\"{}\"", own.join("roms").display());
    std::fs::write(own.join("EmuDeck/settings.ps1"), settings).unwrap();
    own
}

fn is_there(folder: &Path, name: &str) -> bool {
    std::fs::read_dir(folder).is_ok_and(|all| {
        all.flatten().any(|one| {
            let path = one.path();
            path.file_name().is_some_and(|n| n == name) || path.is_dir() && is_there(&path, name)
        })
    })
}

#[test]
fn a_game_is_played_in_the_panel_and_written_down_as_it_ends() {
    let exe = build("retro");
    let own = emudeck();
    // Before there is another thread that could read it.
    std::env::set_var("APPDATA", &own);
    let began = Instant::now();
    let mut data = PathBuf::new();
    let mut run = Run::start(&exe, |folder| data = folder.into());
    let actions = run.tell(|h| h.open(Some(Record::Empty)));
    let (window, back, keys) = told(&mut run, &actions);
    println!("the panel after {} ms", began.elapsed().as_millis());
    assert!(!back && !keys, "the box has the keyboard on the wall");
    // SAFETY: no pointers.
    assert!(!unsafe { IsWindowVisible(window) }.as_bool());
    let how = SWP_NOACTIVATE | SWP_SHOWWINDOW;
    // SAFETY: no pointers.
    unsafe { SetWindowPos(window, Some(HWND_TOPMOST), 40, 40, 980, 592, how) }.unwrap();

    // Until the game was read Enter would ask for files, which a test cannot answer. What was read is written down when it can be
    // played.
    let asked = Instant::now();
    while !is_there(&data, "kept.json") {
        assert!(asked.elapsed() < SOON, "the games were not read");
        std::thread::sleep(Duration::from_millis(20));
    }
    let actions = press(&mut run, "enter");
    assert_eq!(told(&mut run, &actions), (window, true, true));
    println!("{:.1} MB", run.memory() as f64 / 1e6);
    // No input window is behind this one, so nobody has the keyboard for it, and it stands by itself. Esc is the wall.
    std::thread::sleep(Duration::from_millis(2500));
    let actions = press(&mut run, "escape");
    assert_eq!(told(&mut run, &actions), (window, false, false));

    // In the middle of a game.
    let actions = press(&mut run, "enter");
    assert_eq!(told(&mut run, &actions), (window, true, true));
    std::thread::sleep(Duration::from_millis(300));
    run.tell(|h| h.close());
    run.quit_and(|data| {
        assert!(is_there(data, "left.moment") && is_there(data, "kept.json"));
    });
    // SAFETY: no pointers.
    assert!(!unsafe { IsWindow(Some(window)) }.as_bool());
    let _ = std::fs::remove_dir_all(own);
}
