use super::*;
use crate::disk::tests::Temp;
use crate::performance::tests::{Computer, Now};
use crate::shell::tests::{in_english, press, until, Stage};
use std::net::Ipv6Addr;
use std::sync::{Arc, Mutex};

#[test]
fn graphics_drivers_discard_placeholders_duplicates_and_paths() {
    let paths = [
        "<>",
        r"C:\private\d3d10.dll",
        "d3d10.dll",
        r"C:\private\d3d12.dll",
    ]
    .map(String::from);
    assert_eq!(software::drivers(&paths), "d3d10.dll, d3d12.dll");
}

#[test]
fn local_addresses_are_read_as_what_they_are() {
    use ::windows::Win32::Networking::WinSock::SOCKADDR_INET;
    use std::net::SocketAddr;
    for ip in ["192.0.2.12", "::1", "2001:db8::12"] {
        let of = SOCKADDR_INET::from(SocketAddr::new(ip.parse().unwrap(), 0));
        assert_eq!(personal::address(&of), ip.parse().ok());
    }
    assert_eq!(personal::address(&SOCKADDR_INET::default()), None);
}

#[test]
fn sensor_snapshot_is_bounded_fresh_and_excludes_names() {
    let mut data = vec![0u8; 48 + 316];
    data[..4].copy_from_slice(b"SiWH");
    data[4] = 2;
    data[12] = 100;
    data[28] = 1;
    data[32] = 48;
    data[36..40].copy_from_slice(&316u32.to_le_bytes());
    data[40] = 1;
    let e = &mut data[48..];
    e[0] = 7;
    e[12..32].copy_from_slice(b"Drive Remaining Life");
    e[140..146].copy_from_slice(b"secret");
    e[268] = b'%';
    e[284..292].copy_from_slice(&91f64.to_le_bytes());
    let mut rows = Rows::new();
    sensors::parse(&data, 100, &mut rows).unwrap();
    assert!(rows[0].1.contains("91%"));
    assert!(!rows[0].1.contains("secret"));
    for i in 0..data.len() {
        assert!(sensors::parse(&data[..i], 100, &mut Rows::new()).is_none());
    }
    rows.clear();
    sensors::parse(&data, 1000, &mut rows).unwrap();
    assert_eq!(rows[0].1, words::SYS_SENSOR_STALE.text());
    data[40..44].fill(255);
    assert!(sensors::parse(&data, 100, &mut rows).is_none());
}

fn names() -> copy::Names {
    copy::Names {
        computers: vec!["secret-host".into()],
        accounts: vec!["secret-user".into()],
        ..Default::default()
    }
}

fn hardware() -> Hardware {
    Hardware {
        edition: Some(Outside::of("Professional", SHORT)),
        version: Some(Outside::of("24H2", SHORT)),
        board: Some(Outside::of("Board secret-host 10.0.0.1", SHORT)),
        bios: Some(Outside::of("BIOS secret-user", SHORT)),
    }
}

fn inventory() -> Inventory {
    Inventory {
        revision: Some(123),
        peripherals: vec![(words::SYS_MOUSE.text(), vec!["Example Mouse".into()])],
        software: vec![(words::SYS_EDITOR.text(), "EditorXYZ".into())],
        codecs: vec![(words::SYS_VIDEO_DEC, vec!["DecoderXYZ".into()])],
        sensors: vec![(words::SYS_FAN.text(), "1234 RPM".into())],
        programs: vec![["ProgramXYZ", "1.2", "Maker|One", ""]
            .map(Into::into)
            .into()],
        ..Default::default()
    }
}

const ALL: [bool; Section::ALL.len()] = [true; Section::ALL.len()];

fn only(of: &[Section]) -> [bool; Section::ALL.len()] {
    Section::ALL.map(|s| of.contains(&s))
}

/// Gives the computer that is made up, and everything else with it.
fn with<T>(info: Option<&Inventory>, does: impl FnOnce(Readings<'_>) -> T) -> T {
    let mut computer = Computer::usual();
    computer.read(0, Now::Is(0.5));
    does(Readings {
        hub: &computer.hub,
        hardware: &hardware(),
        names: &names(),
        inventory: info,
        programs: None,
        build: 26100,
        now: computer.at(0),
    })
}

fn memory_record() -> Vec<u8> {
    let mut table = vec![0u8; 40];
    table[0] = 17;
    table[1] = 40;
    table[12..14].copy_from_slice(&8192u16.to_le_bytes());
    table[16] = 1;
    table[18] = 0x1a;
    table[21..23].copy_from_slice(&3600u16.to_le_bytes());
    table[23..27].copy_from_slice(&[2, 3, 4, 5]);
    table[32..34].copy_from_slice(&2667u16.to_le_bytes());
    table.extend_from_slice(b"DIMM A\0Maker\0private-serial\0private-asset\0Part XL\0\0");
    // One more place with nothing in it.
    let mut empty = vec![0u8; 40];
    empty[0] = 17;
    empty[1] = 40;
    empty[16] = 1;
    empty.extend_from_slice(b"DIMM B\0\0");
    table.extend(empty);
    // And a slot for a card that is in use.
    table.extend_from_slice(&[9, 8, 0, 0, 1, 0xa5, 0x0d, 4]);
    table.extend_from_slice(b"PCIEX16\0\0");
    table.extend_from_slice(&[127, 4, 0, 0, 0, 0]);
    let mut raw = vec![0, 3, 6, 0];
    raw.extend_from_slice(&(table.len() as u32).to_le_bytes());
    raw.extend(table);
    raw
}

#[test]
fn memory_is_told_by_slot_without_serial_numbers() {
    let raw = memory_record();
    let mut info = Inventory::default();
    firmware::read(&raw, &names(), &mut info).unwrap();
    assert_eq!(info.ram.total, Some(8 << 30));
    assert_eq!((info.ram.slots.len(), info.ram.used().count()), (2, 1));
    assert_eq!(info.slots[0].0, "PCIEX16");
    with(Some(&info), |of| {
        let sheet = of.sheet(Section::Memory);
        // It runs slower than it could, which the person can change.
        let note = sheet.note.clone().unwrap();
        assert!(note.contains("3600") && note.contains("2667"), "{note}");
        let text = markdown::text(&of, &only(&[Section::Memory, Section::Board]));
        for part in [
            "DIMM A", "Maker", "Part XL", "DDR4", "3600", "2667", "PCIEX16",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
        assert!(!text.contains("private-"));
    });
    for end in 0..raw.len() {
        let mut short = raw[..end].to_vec();
        if end >= 8 {
            short[4..8].copy_from_slice(&((end - 8) as u32).to_le_bytes());
        }
        firmware::read(&short, &names(), &mut Inventory::default());
    }
}

#[test]
fn a_screen_tells_its_size_and_year_and_not_its_number() {
    let mut edid = [0u8; 128];
    edid[12..16].copy_from_slice(&0x1234_5678_u32.to_le_bytes());
    (edid[17], edid[21], edid[22]) = (34, 60, 34);
    (edid[54], edid[56], edid[58]) = (1, 0x00, 0xa0);
    (edid[59], edid[61]) = (0xa0, 0x50);
    let mut monitor = monitors::Monitor::default();
    monitors::about(&edid, &mut monitor);
    let texts: Vec<&str> = monitor.rows.iter().map(|(_, t)| &**t).collect();
    assert!(texts[0].contains("27.2"), "{texts:?}");
    assert_eq!(texts[1..], ["2560 \u{d7} 1440", "2024"]);
}

#[test]
fn processors_are_called_by_their_short_names() {
    for (full, short) in [
        (
            "12th Gen Intel(R) Core(TM) i7-12700K",
            "Intel Core i7-12700K",
        ),
        (
            "Intel(R) Core(TM) i5-8250U CPU @ 1.60GHz",
            "Intel Core i5-8250U",
        ),
        (
            "AMD Ryzen 7 7800X3D 8-Core Processor",
            "AMD Ryzen 7 7800X3D",
        ),
        (
            "AMD Ryzen 7 7840U w/ Radeon 780M Graphics",
            "AMD Ryzen 7 7840U w/ Radeon 780M Graphics",
        ),
        (
            "AMD Ryzen 5 5600G with Radeon Graphics",
            "AMD Ryzen 5 5600G",
        ),
    ] {
        assert_eq!(sheets::tidy(full), short);
    }
}

#[test]
fn packages_for_one_language_or_size_are_not_listed() {
    let of = |id| programs::package(id).map(|(name, version)| format!("{name} {version}"));
    assert_eq!(of("A.B_1.2.3.0_x64__8wek").as_deref(), Some("A.B 1.2.3.0"));
    assert_eq!(of("A.B_1.2.3.0_neutral_split.scale-100_8wek"), None);
    assert_eq!(of("odd"), None);
}

#[test]
fn crashes_are_counted_and_only_say_what_failed() {
    let event = |day: u32| {
        format!(
            "<Event><System><Provider Name='Application Error'/><EventID>1000</EventID>\
             <TimeCreated SystemTime='2026-12-{day:02}T01:02:03.000Z'/>\
             <Computer>secret-host</Computer><Security UserID='S-1-5-21-1'/></System><EventData>\
             <Data Name='AppName'>a&amp;b.exe</Data><Data Name='ModuleName'>m.dll</Data>\
             <Data Name='ExceptionCode'>c0000005</Data>\
             <Data Name='AppPath'>C:\\Users\\secret-user\\a.exe</Data></EventData></Event>"
        )
    };
    let all = events::of_programs(&[event(30), event(2)], &names());
    assert_eq!(all.len(), 1);
    assert!(all[0][0].starts_with("2026-12-30"), "{:?}", all[0]);
    assert!(all[0][1].contains("a&b.exe") && all[0][1].contains("c0000005"));
    assert_eq!(all[0][2], "2");
    assert!(!format!("{all:?}").contains("secret"));
    let broken = [
        "".into(),
        "<Event><EventID>x".into(),
        "<Data Name='AppName'>".into(),
    ];
    assert!(events::of_programs(&broken, &names()).is_empty());
    assert!(events::of_windows(&broken).is_empty());
}

#[test]
fn everything_is_shared_unless_it_is_taken_out() {
    assert_eq!(Overview::new().wanted, ALL);
    let info = inventory();
    with(Some(&info), |of| {
        let text = markdown::text(&of, &ALL);
        for part in [
            "24H2",
            "26100.123",
            "Card One",
            "Alpha",
            "Beta",
            "磁盘区 C：",
            "Example Mouse",
            "EditorXYZ",
            "DecoderXYZ",
            "1234 RPM",
            "| ProgramXYZ | 1.2 | Maker\\|One |",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
        assert!(text.starts_with("# "));
        let text = markdown::text(&of, &only(&[Section::Devices]));
        assert!(text.contains("Example Mouse"));
        assert!(!text.contains("Card One") && !text.contains("Alpha"));
        assert_eq!(text.matches("\n## ").count(), 1);
    });
}

#[test]
fn nothing_of_the_persons_own_is_shared_or_on_the_pages() {
    let info = inventory();
    with(Some(&info), |of| {
        let home = of.home();
        let mut text = markdown::text(&of, &ALL);
        text += &format!("{}{:?}", home.title, home.others);
        for private in ["secret-host", "secret-user", "10.0.0.1"] {
            assert!(!text.contains(private), "{text}");
        }
        assert!(text.contains("Board") && text.contains("BIOS"));
    });
}

#[test]
fn versions_are_not_taken_for_addresses_and_days_are_all_alike() {
    assert_eq!(version("1.2.3.4", &names()), "1.2.3.4");
    assert_eq!(version("94.03.58.40.ec", &names()), "94.03.58.40.ec");
    assert!(!version("1.2.3.4 secret-host", &names()).contains("secret"));
    let clean = |path: &str| file(&Outside::of(path, SHORT), &names());
    let app = r"C:\Program Files\WindowsApps\App_1.2.3.4_x64\App.exe";
    assert_eq!(clean(app), app);
    assert!(!clean(r"\\10.20.30.40\share\App.exe").contains("10.20"));
    assert!(!clean(r"C:\Users\1.2.3.4\App.exe").contains("1.2.3.4"));
    // Only of the folder of a package it is known to be a version, and only of that part of it.
    for path in [
        r"C:\nodes\192.168.1.5\agent.exe",
        r"C:\Program Files\WindowsApps\192.168.1.5\App.exe",
        r"C:\Program Files\WindowsApps\App_1.2.3.4_x64\192.168.1.5\App.exe",
    ] {
        assert!(!clean(path).contains("192.168"), "{path}");
    }
    let others = copy::Names {
        accounts: vec!["wang1.2".into(), "2.3".into()],
        ..Default::default()
    };
    let clean = |path: &str| file(&Outside::of(path, SHORT), &others);
    assert!(!clean(r"D:\Apps\wang1.2\x.exe").contains("wang1.2"));
    assert!(!clean(app).contains("1.2.3.4"));
    for (from, to) in [
        ("7-22-2026", "2026-07-22"),
        ("09/14/2021", "2021-09-14"),
        ("2021", "2021"),
        ("99/99/2021", "99/99/2021"),
    ] {
        assert_eq!(day(from), to);
    }
}

#[test]
fn what_is_still_being_read_is_not_taken_for_all_there_is() {
    with(None, |of| {
        let home = of.home();
        assert!(home.title.contains("Windows 11"));
        assert_eq!(home.display.unit, words::READING.text());
        for section in Section::ALL {
            of.sheet(section);
        }
    });
}

#[test]
fn what_is_known_is_told_when_the_readings_do_not_come() {
    let mut info = inventory();
    info.cards = vec![("Card One".into(), vec![("Driver".into(), "1.2.3.4".into())])];
    info.caches = vec![("L9".into(), "9 MB".into())];
    let second = std::time::Duration::from_secs(1);
    let text = markdown::text(
        &Readings {
            hub: &crate::metrics::hub::Hub::new(second, || ()),
            hardware: &hardware(),
            names: &names(),
            inventory: Some(&info),
            programs: None,
            build: 26100,
            now: Instant::now(),
        },
        &ALL,
    );
    for part in ["### Card One", "1.2.3.4", "9 MB"] {
        assert!(text.contains(part), "{part}: {text}");
    }
}

fn home_of(computer: &Computer, second: u32) -> Home {
    Readings {
        hub: &computer.hub,
        hardware: &hardware(),
        names: &names(),
        inventory: None,
        programs: None,
        build: 26100,
        now: computer.at(second),
    }
    .home()
}

#[test]
fn what_cannot_be_had_is_neither_being_read_nor_missing() {
    use crate::source::Lack;
    let mut computer = Computer::usual();
    computer.read_with(0, |_| Now::None(Lack::Denied), GAP);
    let at = computer.at(0);
    let processors = &mut computer.hub.processors;
    processors.give(Err(Lack::Denied), at, GAP);
    let home = home_of(&computer, 0);
    let (none, why) = (words::UNAVAILABLE.text(), words::LACK_DENIED.text());
    assert_eq!((&home.processor.name, &home.processor.about), (&none, &why));
    assert_eq!((&home.memory.unit, &home.memory.about), (&none, &why));
    // The list of the disks is there before what is known of each.
    let mut computer = Computer::usual();
    computer.read(0, Now::Hangs);
    let storage = home_of(&computer, 0).storage;
    assert_eq!(storage.unit, words::READING.text());
    // One that sleeps is not asked, and the others are not all there is.
    computer.read(1, Now::Is(0.5));
    let (at, disks) = (computer.at(1), computer.disks.clone());
    let asleep = |computer: &mut Computer, n: usize| {
        let source = computer.hub.disk(&disks[n].plugged);
        source.give(Err(Lack::Asleep), at, GAP);
    };
    asleep(&mut computer, 1);
    let storage = home_of(&computer, 1).storage;
    assert_eq!(storage.about, words::SYS_DISKS_SOME.with(&["1", "2"]));
    asleep(&mut computer, 0);
    let storage = home_of(&computer, 1).storage;
    assert_eq!(storage.unit, none);
    assert_eq!(storage.about, words::LACK_ASLEEP.text());
    computer.disks.clear();
    computer.read(2, Now::Is(0.5));
    let storage = home_of(&computer, 2).storage;
    assert_eq!(storage.unit, words::NO_DISK.text());
}

const GAP: Duration = Duration::from_secs(10);

/// A reading of one program, of which it is known what it does or not yet.
fn give_program(computer: &mut Computer, processor: Shown<f64>) {
    let mut process = crate::processes::tests::entry(7, "Busy.exe", 0).of;
    process.processor = processor;
    let list = crate::metrics::processes::List {
        all: Arc::new(vec![process]),
        has_sequences: true,
    };
    let at = computer.at(0);
    computer.hub.processes.give(Ok(list), at, GAP);
}

#[test]
fn what_a_program_does_is_not_0_before_it_is_known() {
    let of = |processor| {
        let mut computer = Computer::usual();
        give_program(&mut computer, processor);
        let all = Snapshot::read(&computer.hub, computer.at(0)).value();
        running::programs(&all.unwrap(), &names())[0][2].clone()
    };
    assert_eq!(of(Shown::Reading), words::UNAVAILABLE.text());
    assert_eq!(of(Shown::Value(0.5)), "50%");
}

fn colors_of(dark: bool) -> crate::theme::Palette {
    let look = crate::system::Look {
        dark,
        contrast: None,
        text: 1.,
    };
    crate::theme::palette(0, &look)
}

#[test]
fn the_picture_has_what_is_wanted_and_no_room_for_the_rest() {
    let size = |wanted: [bool; Section::ALL.len()]| {
        let info = inventory();
        let home = with(Some(&info), |of| of.home());
        let png = picture::Picture {
            home,
            other: "Other".into(),
            foot: "Foot".into(),
            colors: colors_of(false),
            wanted,
        };
        let png = image::load_from_memory(&png.png().unwrap()).unwrap();
        let all = png.to_rgb8();
        // Something is drawn on it.
        assert!(all.pixels().any(|p| p != all.get_pixel(0, 0)));
        (png.width(), png.height())
    };
    let (wide, all) = size(ALL);
    assert_eq!(wide, 2000);
    let (_, two) = size(only(&[Section::Processor, Section::Memory]));
    let (_, one) = size(only(&[Section::Memory, Section::Programs]));
    assert!(all > two && two > one, "{all} {two} {one}");
}

#[test]
fn a_file_is_only_replaced_by_its_full_name() {
    let temp = Temp::new();
    let path = temp.0.join("mine");
    share::save(path.clone(), b"one", "md").unwrap();
    assert!(share::save(path.clone(), b"two", "md").is_err());
    let path = path.with_extension("md");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "one");
    // Windows has asked about that one.
    share::save(path.clone(), b"two", "md").unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "two");
}

#[gpui::test]
fn the_pages_and_what_is_shared_are_reached_by_the_keyboard(cx: &mut gpui::TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start(cx);
    let taken = Arc::new(Mutex::new(String::new()));
    let clipboard = taken.clone();
    shell.update(cx, |s, _| {
        s.reader.is_given = true;
        s.processes.clipboard = Arc::new(move |text, _| {
            *clipboard.lock().unwrap() = String::from_utf16_lossy(text);
            true
        });
    });
    let take = || std::mem::take(&mut *taken.lock().unwrap());
    press(&shell, cx, "page-overview");
    shell.update(cx, |s, cx| {
        let mut computer = Computer::usual();
        computer.read(0, Now::Is(0.4));
        s.reader.hub = Some(computer.hub);
        s.overview.hardware = Some(hardware());
        s.overview.names = Some(names());
        s.update_overview(cx);
    });
    cx.run_until_parked();
    // Not everything has been read: half of it is not handed out.
    press(&shell, cx, "overview-share");
    press(&shell, cx, "share-copy");
    cx.run_until_parked();
    assert_eq!(take(), "");
    shell.update(cx, |s, cx| {
        s.overview.inventory = Some(inventory());
        s.make_shared(cx);
    });
    cx.run_until_parked();
    // Nor after the first reading of the programs, which does not say what they do.
    for processor in [Shown::Reading, Shown::Value(0.5)] {
        press(&shell, cx, "share-copy");
        cx.run_until_parked();
        assert_eq!(take(), "");
        shell.update(cx, |s, cx| {
            let mut computer = Computer::usual();
            computer.read(0, Now::Is(0.4));
            give_program(&mut computer, processor);
            let at = computer.at(0);
            s.reader.hub = Some(computer.hub);
            s.share_programs(at, cx);
        });
        cx.run_until_parked();
    }
    press(&shell, cx, "share-copy");
    until(&shell, cx, |_| !taken.lock().unwrap().is_empty());
    let text = take();
    assert!(text.contains("| Busy.exe | 1 | 50% |"), "{text}");
    assert!(
        text.contains("Card One") && text.contains("Alpha"),
        "{text}"
    );
    press(&shell, cx, "share-card");
    press(&shell, cx, "share-copy");
    until(&shell, cx, |_| !taken.lock().unwrap().is_empty());
    let text = take();
    assert!(
        text.contains("Alpha") && !text.contains("### Card One"),
        "{text}"
    );
    // As a picture, where the person says. The ending may be left out.
    let temp = Temp::new();
    let path = temp.0.join("mine");
    press(&shell, cx, "share-picture");
    let to = path.clone();
    cx.simulate_new_path_selection(move |_| Some(to));
    until(&shell, cx, |s| !s.overview.saving);
    let saved = std::fs::read(path.with_extension("png")).unwrap();
    assert!(saved.starts_with(b"\x89PNG"));
    shell.update(cx, |s, _| {
        assert_eq!(s.overview.word.text(), words::SYS_PICTURE_SAVED.text());
        // Of programs there is nothing in it.
        let before = s.overview.wanted;
        s.overview.wanted = only(&[Section::Programs]);
        assert_eq!(s.cannot_draw(), Some(words::SYS_PICTURE_PICK.text()));
        s.overview.wanted = before;
    });
    press(&shell, cx, "share-all");
    press(&shell, cx, "share-all");
    shell.update(cx, |s, _| assert!(!s.overview.wanted.contains(&true)));
    press(&shell, cx, "share-copy");
    cx.run_until_parked();
    assert_eq!(take(), "");
    press(&shell, cx, "share-close");
    assert!(!shell.update(cx, |s, _| s.has_popup()));
    // What ran then is not taken for what runs when it is copied later.
    shell.update(cx, |s, cx| s.copy_overview(cx));
    until(&shell, cx, |_| !taken.lock().unwrap().is_empty());
    let text = take();
    assert!(!text.contains("Busy.exe"), "{text}");
    assert!(text.contains(&*words::SYS_NOT_READ.text()), "{text}");
    // Every page can be drawn, and copied by itself.
    for section in Section::ALL {
        if section != Section::Running {
            press(&shell, cx, &format!("overview-{}", section.key()));
            shell.update(cx, |s, _| assert_eq!(s.overview.at, Place::Of(section)));
        }
    }
    press(&shell, cx, "overview-storage");
    // On a busy computer what was read first is too old by now.
    shell.update(cx, |s, _| {
        let mut computer = Computer::usual();
        computer.read(0, Now::Is(0.4));
        s.reader.hub = Some(computer.hub);
    });
    press(&shell, cx, "overview-copy");
    until(&shell, cx, |_| !taken.lock().unwrap().is_empty());
    let text = take();
    assert!(
        text.contains("Alpha") && !text.contains("EditorXYZ"),
        "{text}"
    );
    // What is the person's own is neither copied nor kept.
    shell.update(cx, |s, cx| {
        s.overview.at = Place::Private;
        s.overview.personal = Some(vec![(words::SYS_USER.text(), "sensitive-account".into())]);
        s.update_overview(cx);
        s.copy_overview(cx);
        let text = s.overview_readings().map(|of| markdown::text(&of, &ALL));
        assert!(!text.unwrap().contains("sensitive-account"));
    });
    cx.run_until_parked();
    assert_eq!(take(), "");
    shell.update(cx, |s, _| {
        let controls = s.controls.borrow().names();
        assert!(!controls.iter().any(|n| n == "overview-copy"));
    });
    press(&shell, cx, "overview-home");
    shell.update(cx, |s, _| assert!(s.overview.personal.is_none()));
    press(&shell, cx, "page-processes");
    assert_eq!(shell.update(cx, |s, _| s.page), Page::Processes);
}

/// The labels that were read once come from elsewhere here, so only what is put together is looked at.
#[test]
fn all_of_it_is_in_english_as_well() {
    lang::with(lang::Lang::En, || {
        let mut info = inventory();
        firmware::read(&memory_record(), &names(), &mut info).unwrap();
        with(Some(&info), |of| {
            let home = of.home();
            let all = [
                markdown::text(&of, &ALL),
                format!("{home:?}"),
                format!("{:?}", Section::ALL.map(|s| of.sheet(s))),
                uptime(61).into(),
                uptime(1440).into(),
            ];
            for line in all.iter().flat_map(|text| text.lines()) {
                assert!(!lang::has_chinese(line), "{line}");
            }
            assert_eq!(all[3], "Up for 1 hour 1 minute");
            assert_eq!(all[4], "Up for 1 day 0 hours");
        });
    });
}

#[gpui::test]
fn the_pages_are_in_english(cx: &mut gpui::TestAppContext) {
    lang::with(lang::Lang::En, || {
        let stage = Stage::new();
        let (shell, cx) = stage.start(cx);
        shell.update(cx, |s, _| s.reader.is_given = true);
        press(&shell, cx, "page-overview");
        assert!(in_english(cx).contains(&*words::LOADING.text()));
        shell.update(cx, |s, cx| {
            let mut computer = Computer::usual();
            computer.read(0, Now::Is(0.4));
            s.reader.hub = Some(computer.hub);
            s.overview.hardware = Some(hardware());
            s.overview.names = Some(names());
            s.overview.inventory = Some(inventory());
            s.update_overview(cx);
        });
        cx.run_until_parked();
        assert!(in_english(cx).contains("This PC"));
        for section in Section::ALL.into_iter().filter(|s| *s != Section::Running) {
            press(&shell, cx, &format!("overview-{}", section.key()));
            let name = section.name().text();
            assert!(in_english(cx).contains(&*name), "{name}");
        }
        press(&shell, cx, "overview-home");
        press(&shell, cx, "overview-share");
        assert!(in_english(cx).contains("Save as PNG…"));
    });
}

#[gpui::test]
fn another_language_reads_it_again(cx: &mut gpui::TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start(cx);
    shell.update(cx, |s, _| s.reader.is_given = true);
    press(&shell, cx, "page-overview");
    shell.update(cx, |s, cx| {
        s.overview.inventory = Some(inventory());
        s.overview.text = Some("kept".into());
        s.overview.word = words::OVERVIEW_SAVED.into();
        lang::with(lang::Lang::En, || {
            s.overview_in_another_language(cx);
            assert_eq!(s.overview.word.text(), words::OVERVIEW_SAVED.text());
            assert!(!lang::has_chinese(&s.overview.word.text()));
            // None of what was read in the other one is shown or handed out.
            assert!(s.overview.inventory.is_none() && s.overview.text.is_none());
        });
    });
}

/// Writes what would be shared of this very computer where `OVERVIEW_MD` says, to be read.
#[test]
#[ignore = "of the computer it runs on"]
fn of_this_computer() {
    // `FT_PLUGIN_LANGUAGE=en` for the English one.
    let language = lang::Lang::of(&std::env::var(lang::VARIABLE).unwrap_or_default());
    lang::with(language.unwrap_or(lang::Lang::Zh), write_this_computer);
}

fn write_this_computer() {
    let Some(path) = std::env::var_os("OVERVIEW_MD") else {
        return;
    };
    let mut hub = crate::metrics::hub::Hub::new(std::time::Duration::from_secs(1), || ());
    let pace = crate::metrics::hub::Pace::all(std::time::Duration::from_secs(1));
    hub.set_pace(pace, Instant::now());
    let end = Instant::now() + std::time::Duration::from_secs(5);
    while Instant::now() < end {
        hub.tick(Instant::now());
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let names = crate::processes::names::read().unwrap();
    let hardware = windows::read();
    let begin = Instant::now();
    let awake: Awake = Arc::new(hub.power());
    let info = windows::inventory(&names, &awake);
    println!("inventory: {:?}", begin.elapsed());
    let now = Instant::now();
    let programs = Snapshot::read(&hub, now);
    let of = Readings {
        hub: &hub,
        hardware: &hardware,
        names: &names,
        inventory: Some(&info),
        programs: Some(programs.as_ref()),
        build: crate::system::build(),
        now,
    };
    let begin = Instant::now();
    let text = markdown::text(&of, &ALL);
    println!("text: {:?}, {} bytes", begin.elapsed(), text.len());
    for name in names.computers.iter().chain(&names.accounts) {
        let is_there = text.to_lowercase().contains(&name.to_lowercase());
        println!("a name of {} letters is in it: {is_there}", name.len());
    }
    std::fs::write(&path, text).unwrap();
    for dark in [false, true] {
        let png = picture::Picture {
            home: of.home(),
            other: words::SYS_MD_TITLE.text().into(),
            foot: words::SYS_PICTURE_BY.with(&["2027-01-01 12:00:00"]).into(),
            colors: colors_of(dark),
            wanted: ALL,
        };
        let end = if dark { "dark.png" } else { "png" };
        let begin = Instant::now();
        let png = png.png().unwrap();
        println!("picture: {:?}, {} bytes", begin.elapsed(), png.len());
        std::fs::write(std::path::Path::new(&path).with_extension(end), png).unwrap();
    }
}

#[test]
fn what_guards_the_computer_is_told_by_the_best_of_each_kind() {
    let (good, poor, rests) = (
        Some(words::SYS_HEALTH_GOOD),
        Some(words::SYS_HEALTH_POOR),
        Some(words::SYS_HEALTH_RESTS),
    );
    let guard = |states: &[Option<u32>]| programs::guard(Some(true), states);
    // On, off, out of date and put off, as Windows writes them.
    let (on, off) = (Some(0x61100), Some(0x60100));
    assert_eq!(guard(&[]), None);
    assert_eq!(guard(&[on]), good);
    assert_eq!(guard(&[off]), poor);
    assert_eq!(guard(&[Some(0x61110)]), poor);
    assert_eq!(guard(&[off, Some(0x62100)]), rests);
    // Windows' own is off while there is another.
    assert_eq!(guard(&[off, on]), good);
    // The one that cannot be read may be the one that is on.
    assert_eq!(guard(&[off, None]), None);
    assert_eq!(guard(&[on, None]), good);
    // What is left there from when the Security Center ran is not how it is now.
    assert_eq!(programs::guard(Some(false), &[on]), None);
    assert_eq!(programs::guard(None, &[on]), None);
}

#[test]
fn a_firewall_is_well_only_when_all_of_it_is_known_to_be_on() {
    let (good, poor) = (Some(words::SYS_HEALTH_GOOD), Some(words::SYS_HEALTH_POOR));
    let firewall = programs::own_firewall;
    let (on, off) = (Some(1), Some(0));
    assert_eq!(firewall(Some(true), [on; 3]), good);
    assert_eq!(firewall(Some(true), [on, off, on]), poor);
    assert_eq!(firewall(Some(true), [None, off, on]), poor);
    assert_eq!(firewall(Some(true), [on, None, None]), None);
    assert_eq!(firewall(Some(true), [None; 3]), None);
    // It is set to be on, and does not run.
    assert_eq!(firewall(Some(false), [on; 3]), poor);
    assert_eq!(firewall(None, [on; 3]), None);
}

#[test]
fn the_servers_of_names_are_read_from_both_ways_of_writing_them() {
    let all = personal::servers_in;
    assert_eq!(all("192.0.2.1,2001:db8::1"), ["192.0.2.1", "2001:db8::1"]);
    assert_eq!(all("192.0.2.1 192.0.2.2"), ["192.0.2.1", "192.0.2.2"]);
    assert!(all("").is_empty() && all("name.example").is_empty());

    // By DHCPv6 they come as they are.
    let (one, two): (Ipv6Addr, Ipv6Addr) = (
        "2001:db8::1".parse().unwrap(),
        "2001:db8::2".parse().unwrap(),
    );
    let both = [one.octets(), two.octets()].concat();
    assert_eq!(personal::servers_of(&both), ["2001:db8::1", "2001:db8::2"]);
    assert!(personal::servers_of(&both[..31]).is_empty());
    assert!(personal::servers_of(&[]).is_empty());
}
