//! A computer that is made up, for the store's pictures: nobody's own is in them (`tests/store.rs`).
use super::firmware::{Ram, Slot};
use super::hardware::Adapter;
use super::monitors::Monitor;
use super::{Hardware, Inventory};
use crate::metrics::outside::{Outside, SHORT};
use crate::words::{self, trial, Word};
use gpui::SharedString;

pub fn hardware() -> Hardware {
    let of = |text| Some(Outside::of(text, SHORT));
    Hardware {
        edition: of("Professional"),
        version: of("26H2"),
        board: of("Example Board X1"),
        bios: of("2.10"),
    }
}

fn rows(all: &[(Word, &str)]) -> Vec<(SharedString, SharedString)> {
    let row = |(label, text): &(Word, &str)| (label.text(), SharedString::from((*text).to_owned()));
    all.iter().map(row).collect()
}

fn names(all: &[&str]) -> Vec<SharedString> {
    all.iter().map(|n| (*n).to_owned().into()).collect()
}

fn slot(n: usize) -> Slot {
    Slot {
        place: Some(format!("DIMM {n}").into()),
        size: Some(8 << 30),
        is_used: true,
        kind: "DDR5",
        rated: Some(6000),
        set: Some(6000),
        rows: rows(&[
            (words::SYS_CAPACITY, "8.0 GB"),
            (words::SYS_KIND, "DDR5"),
            (words::SYS_MADE_BY, "Example Memory"),
            (words::SYS_SET, "6000 MT/s"),
        ]),
    }
}

pub fn inventory() -> Inventory {
    // As the cards are called that go with it.
    let card = trial::MADE_CARD.text();
    let built_in = trial::MADE_BUILT_IN.text();
    Inventory {
        revision: Some(7462),
        boot: Some("UEFI".into()),
        tpm: Some("TPM 2.0".into()),
        is_secure: Some(true),
        system: rows(&[(words::SYS_ZONE, "UTC")]),
        board: rows(&[(words::SYS_MAKER, "Example Boards")]),
        caches: vec![(words::SYS_CACHE.with(&["3"]), "30.0 MB".into())],
        isa: names(&["SSE4.2", "AES", "AVX2", "SHA"]),
        ram: Ram {
            slots: vec![slot(1), slot(2)],
            total: Some(16 << 30),
            most: Some(128 << 30),
        },
        monitors: vec![Monitor {
            name: trial::MADE_DISPLAY.text(),
            inches: Some(27.),
            size: Some("2560 \u{d7} 1440".into()),
            rate: Some("165 Hz".into()),
            link: "DisplayPort",
            rows: rows(&[
                (words::SYS_RESOLUTION, "2560 \u{d7} 1440"),
                (words::SYS_RATE, "165 Hz"),
                (words::SYS_SCALE, "125%"),
            ]),
        }],
        cards: vec![
            (card.clone(), rows(&[(words::SYS_DRIVER, "32.0.15.9000")])),
            (built_in, rows(&[(words::SYS_DRIVER, "32.0.101.7000")])),
        ],
        links: vec![(card, "PCIe 5.0 \u{d7}16".into(), "PCIe 5.0 \u{d7}16".into())],
        adapters: vec![Adapter {
            name: trial::MADE_NETWORK.text(),
            is_wireless: false,
            speed: Some(2_500_000_000),
            rows: rows(&[(words::SYS_LINK_SPEED, "2.5 Gbps")]),
        }],
        peripherals: vec![
            (words::SYS_KEYBOARD.text(), names(&["Example Keyboard"])),
            (words::SYS_MOUSE.text(), names(&["Example Mouse"])),
        ],
        tools: vec![("Git".into(), "2.53.0".into())],
        programs: vec![
            names(&["Example Notes", "4.2", "Example Studio", "2026-12-18"]),
            names(&["Example Player", "1.8", "Example Media", "2026-11-02"]),
        ],
        ..Inventory::default()
    }
}
