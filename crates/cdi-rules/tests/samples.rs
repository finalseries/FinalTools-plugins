//! What the rules say of some disks (UPSTREAM.md). Each has its model, its firmware and what it is, its attributes with their
//! number, value, worst and raw, and after `=` what is made of it, which `CDI_SAMPLES=write` writes anew.
#![cfg(windows)]

use cdi_rules::{name, read, Disk, Page};

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/samples.txt");

fn page<'a>(lines: impl Iterator<Item = &'a str>) -> Page {
    let mut page = [0; 512];
    for (i, line) in lines.enumerate() {
        let parts: Vec<_> = line.split_whitespace().collect();
        let [id, now, worst, raw] = parts[..] else {
            panic!("{line}")
        };
        let to = &mut page[2 + 12 * i..][..12];
        to[0] = u8::from_str_radix(id, 16).unwrap();
        (to[3], to[4]) = (now.parse().unwrap(), worst.parse().unwrap());
        to[5..11].copy_from_slice(&raw.parse::<u64>().unwrap().to_le_bytes()[..6]);
    }
    page
}

/// The same disk with what the rules say now.
fn again(of: &str) -> String {
    let lines: Vec<_> = of.lines().filter(|l| !l.starts_with('=')).collect();
    let about: Vec<_> = lines[0].split(" | ").collect();
    let [model, firmware, kind] = about[..] else {
        panic!("{}", lines[0])
    };
    let page = page(lines[1..].iter().copied());
    let ssd = kind == "SSD";
    let said = read(&Disk {
        model,
        firmware,
        ssd,
        page: &page,
    })
    .unwrap();
    let mut out = lines.join("\n") + &format!("\n= {}", said.key);
    let mut put = |name: &str, is: Option<i64>| {
        out += &is.map_or(String::new(), |n| format!(", {name} {n}"));
    };
    put("life", said.life.map(Into::into));
    put("hours", said.hours.map(Into::into));
    put("starts", said.starts.map(Into::into));
    put("temperature", said.temperature.map(Into::into));
    put("written", said.written.map(Into::into));
    put("read", said.read.map(Into::into));
    put("nand", said.nand.map(Into::into));
    if said.known || kind == "HDD" {
        out
    } else {
        out + ", of a maker it does not know"
    }
}

#[test]
fn the_rules_say_what_they_said_before() {
    let before = std::fs::read_to_string(FILE).unwrap().replace('\r', "");
    let now: Vec<_> = before.trim().split("\n\n").map(again).collect();
    let now = now.join("\n\n") + "\n";
    if std::env::var_os("CDI_SAMPLES").is_some_and(|v| v == "write") {
        std::fs::write(FILE, now).unwrap();
    } else {
        assert!(now == before, "other than in samples.txt:\n{now}");
    }
}

#[test]
fn a_page_of_anything_is_survived() {
    for seed in 1..2000_u32 {
        let mut n = seed;
        let page = std::array::from_fn(|_| {
            n = n.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (n >> 16) as u8
        });
        let models = ["", "INTEL SSD", "SAMSUNG SV", "SanDisk SD", "坏\0名"];
        let model = models[seed as usize % models.len()];
        let said = read(&Disk {
            model,
            firmware: "",
            ssd: seed % 2 == 0,
            page: &page,
        })
        .unwrap();
        assert!(said.life.is_none_or(|l| l <= 100));
    }
    let none = read(&Disk {
        model: "X",
        firmware: "",
        ssd: false,
        page: &[0; 512],
    })
    .unwrap();
    assert_eq!(
        (none.hours, none.temperature, none.written),
        (None, None, None)
    );
}

#[test]
fn a_name_is_of_that_maker() {
    assert_eq!(name("Smart", 5), Some("重新分配扇区数"));
    assert_eq!((name("SmartNobody", 5), name("Smart", 0)), (None, None));
}
