//! What is said of each part. The pages draw it, and the shared text is made of the same.
use std::time::Instant;

use gpui::SharedString;

use super::model::{Drawn, Figure, Group, Row, Rows, Section, Sheet};
use super::{detail, hardware, product, uptime, windows, Hardware, Inventory};
use crate::metrics::cards::Load;
use crate::metrics::disks::{Disk, Kind, Space};
use crate::metrics::hub::Hub;
use crate::metrics::sys::card::{self, Engine};
use crate::performance::units::{apart, bits_a_second, bytes, bytes_a_second, degrees};
use crate::performance::units::{gigahertz, megahertz, out_of, percent};
use crate::processes::copy::Names;
use crate::processes::Snapshot;
use crate::source::{Lack, Shown};
use crate::words::{self, Word};

pub struct Readings<'a> {
    pub hub: &'a Hub,
    pub hardware: &'a Hardware,
    pub names: &'a Names,
    /// None while it is being read.
    pub inventory: Option<&'a Inventory>,
    /// None where they are not read for this.
    pub programs: Option<Shown<&'a Snapshot>>,
    pub build: u32,
    pub now: Instant,
}

/// One card of the computer, with what it does now.
pub struct Card<'a> {
    pub name: SharedString,
    pub shown: Shown<&'a Load>,
}

impl Card<'_> {
    pub fn is_separate(&self) -> Option<bool> {
        match self.shown.as_ref().value()?.about.kind {
            card::Kind::Separate => Some(true),
            card::Kind::BuiltIn => Some(false),
            card::Kind::Unsaid => None,
        }
    }

    /// Its own memory at most.
    pub fn memory(&self) -> Option<u64> {
        let about = &self.shown.as_ref().value()?.about;
        about.dedicated.filter(|n| *n > 0)
    }
}

pub struct Drive {
    pub letter: char,
    pub free: Shown<u64>,
    pub size: Shown<u64>,
    pub format: Option<&'static str>,
}

impl Drive {
    /// How much of it is used, and whether there is little left.
    pub fn used(&self) -> Option<(f64, bool)> {
        let (free, size) = (self.free.value()?, self.size.value()?);
        let share = (size > 0).then(|| 1. - free as f64 / size as f64)?;
        Some((share, share >= 0.9))
    }

    fn row(&self) -> Row {
        let label = words::VOLUME.with(&[&self.letter.to_string()]);
        let text = self.free.and_then(|free| {
            self.size.map(|size| {
                let text = words::SYS_FREE.with(&[&bytes(free as f64), &bytes(size as f64)]);
                match self.format {
                    Some(format) => detail(&text, format),
                    None => text,
                }
            })
        });
        let row = Row {
            label,
            ..Row::shown(words::VOLUMES, text)
        };
        match self.used() {
            Some((share, is_low)) => row.with_bar(share, is_low),
            None => row,
        }
    }
}

fn row<T>(label: Word, of: Shown<T>, text: impl FnOnce(T) -> SharedString) -> Row {
    Row::shown(label, of.map(text))
}

fn told(rows: &Rows) -> impl Iterator<Item = Row> + '_ {
    rows.iter()
        .map(|(label, text)| Row::new(label.clone(), text.clone()))
}

fn on(is: bool) -> SharedString {
    if is { words::ON } else { words::OFF }.text()
}

/// Without what every one of them has in its name.
pub fn tidy(name: &str) -> String {
    let mut name = name
        .replace("(R)", "")
        .replace("(TM)", "")
        .replace("(tm)", "")
        .replace(" CPU", "");
    if let Some(at) = name.find(" @ ") {
        name.truncate(at);
    }
    if let Some(at) = name.find(" with Radeon") {
        name.truncate(at);
    }
    let mut parts: Vec<&str> = name.split_whitespace().collect();
    if let Some(at) = parts.iter().position(|p| *p == "Gen") {
        parts.drain(at.saturating_sub(1)..=at);
    }
    if parts.last() == Some(&"Processor") {
        parts.pop();
        if parts.last().is_some_and(|p| p.ends_with("-Core")) {
            parts.pop();
        }
    }
    parts.join(" ")
}

fn bus(of: u32) -> Option<&'static str> {
    Some(match of {
        1 => "SCSI",
        3 => "ATA",
        7 => "USB",
        8 => "RAID",
        9 => "iSCSI",
        10 => "SAS",
        11 => "SATA",
        12 => "SD",
        13 => "MMC",
        17 => "NVMe",
        19 => "UFS",
        _ => return None,
    })
}

fn kind(of: Kind) -> SharedString {
    match of {
        Kind::Hard => words::HARD_DISK,
        Kind::SolidState => words::SOLID_STATE,
    }
    .text()
}

fn engine(of: Engine) -> Word {
    match of {
        Engine::Draw => words::SYS_ENGINE_DRAW,
        Engine::Copy => words::SYS_ENGINE_COPY,
        Engine::Encode => words::SYS_ENGINE_ENCODE,
        Engine::Decode => words::SYS_ENGINE_DECODE,
        Engine::Other => words::SYS_ENGINE_OTHER,
    }
}

impl<'a> Readings<'a> {
    pub fn sheet(&self, of: Section) -> Sheet {
        let mut sheet = Sheet {
            title: of.name().text(),
            ..Sheet::default()
        };
        match of {
            Section::Processor => self.processor(&mut sheet),
            Section::Memory => self.memory(&mut sheet),
            Section::Card => self.card(&mut sheet),
            Section::Display => self.display(&mut sheet),
            Section::Storage => self.storage(&mut sheet),
            Section::System => self.system(&mut sheet),
            Section::Board => self.board(&mut sheet),
            Section::Network => self.network(&mut sheet),
            Section::Devices => self.devices(&mut sheet),
            Section::Software => self.software(&mut sheet),
            Section::Programs => self.programs(&mut sheet),
            Section::Drivers => self.drivers(&mut sheet),
            Section::Codecs => self.codecs(&mut sheet),
            Section::Sensors => self.sensors(&mut sheet),
            Section::Running => self.running(&mut sheet),
        }
        sheet
    }

    pub fn windows(&self) -> SharedString {
        let edition = self.hardware.edition.as_ref().map(|e| e.shown());
        let edition = match edition.as_deref() {
            Some("Professional") => words::SYS_PRO.text(),
            Some("ProfessionalWorkstation") => words::SYS_WORKSTATION.text(),
            Some("Core" | "CoreCountrySpecific" | "CoreSingleLanguage") => words::SYS_HOME.text(),
            Some("Enterprise") => words::SYS_ENTERPRISE.text(),
            Some("Education") => words::SYS_EDUCATION.text(),
            _ => self.own(&self.hardware.edition),
        };
        let number = if self.build >= 22_000 { "11" } else { "10" };
        format!("Windows {number} {edition}")
            .trim_end()
            .to_owned()
            .into()
    }

    fn own(&self, of: &Option<crate::metrics::outside::Outside>) -> SharedString {
        let of = of.as_ref();
        of.map(|of| product(of, self.names)).unwrap_or_default()
    }

    pub fn version(&self) -> SharedString {
        self.own(&self.hardware.version)
    }

    pub fn build(&self) -> SharedString {
        match self.inventory.and_then(|i| i.revision) {
            Some(revision) => format!("{}.{revision}", self.build).into(),
            None => self.build.to_string().into(),
        }
    }

    pub fn board_name(&self) -> SharedString {
        match self.own(&self.hardware.board) {
            name if name.is_empty() => words::UNAVAILABLE.text(),
            name => name,
        }
    }

    pub fn bios(&self) -> SharedString {
        self.own(&self.hardware.bios)
    }

    /// The one with the most memory of its own first.
    pub fn cards(&self) -> Shown<Vec<Card<'a>>> {
        self.hub.cards(self.now).map(|all| {
            let card = |c: crate::metrics::hub::Row<'a, _, Load>| Card {
                name: self.card_name(c.of),
                shown: c.shown,
            };
            let mut all: Vec<Card<'a>> = all
                .into_iter()
                .filter(|c| !c.shown.value().is_some_and(|l| l.is_software))
                .map(card)
                .collect();
            all.sort_by_key(|c| std::cmp::Reverse(c.memory()));
            all
        })
    }

    fn card_name(&self, of: &crate::metrics::sys::plug::Card) -> SharedString {
        tidy(&product(&of.name, self.names)).into()
    }

    /// How a card is connected: what it uses now, and the most there could be.
    pub fn link_of(&self, name: &str) -> Option<&'a (SharedString, SharedString, SharedString)> {
        let links = &self.inventory?.links;
        links.iter().find(|(of, ..)| tidy(of) == name)
    }

    pub fn disks(&self) -> Shown<Vec<Shown<&'a Disk>>> {
        let all = self.hub.disks(self.now);
        all.map(|all| all.into_iter().map(|d| d.shown).collect())
    }

    fn drive(
        row: &crate::metrics::hub::Row<'_, crate::metrics::sys::plug::Volume, Space>,
    ) -> Drive {
        let space = row.shown;
        Drive {
            letter: row.of.letter,
            free: space.and_then(|s| s.free),
            size: space.and_then(|s| s.size),
            format: space.value().and_then(|s| s.format),
        }
    }

    pub fn drives(&self) -> Vec<Drive> {
        let all = self.hub.volumes(self.now).value().unwrap_or_default();
        all.iter().map(Self::drive).collect()
    }

    fn processor(&self, sheet: &mut Sheet) {
        let now = self.hub.processors.shown(self.now);
        let Some(cpu) = now.value() else {
            let why = row(words::PROCESSOR, now, |_| SharedString::default());
            sheet.rows(words::SYS_NOW.text(), vec![why]);
            // The rest does not depend on it.
            if let Some(info) = self.inventory {
                let facts = told(&info.caches).chain(told(&info.cpu)).collect();
                sheet.rows(words::SYS_FACTS.text(), facts);
                sheet.names(words::SYS_ISA, &info.isa);
            }
            return;
        };
        let chip = &cpu.chip;
        let full = self.own(&chip.name);
        if !full.is_empty() {
            sheet.title = tidy(&full).into();
            if sheet.title != full {
                sheet.subtitle = full.clone();
            }
        }
        let cores = chip.cores.value();
        for (label, number) in [
            (words::CORES, cores.map(|c| c.all)),
            (words::THREAD_COUNT, cores.map(|c| c.threads)),
        ] {
            let number = number.map(|n| n.to_string());
            sheet
                .figures
                .extend(number.map(|n| Figure::new(label, n, "")));
        }
        for (label, text) in [
            (words::CLOCK, cpu.clock.value().map(gigahertz)),
            (words::USAGE, cpu.all.value().map(percent)),
            (words::TEMPERATURE, cpu.warmth.value().map(degrees)),
        ] {
            sheet
                .figures
                .extend(text.map(|text| Figure::apart(label, &text)));
        }
        let info = self.inventory;
        sheet.drawn = cores.filter(|c| c.saving > 0).map(|c| Drawn::Cores {
            fast: c.all - c.saving,
            saving: c.saving,
            cache: info.and_then(|i| i.caches.last().map(|(l, n)| detail(l, n))),
        });
        let mut facts = vec![row(words::SYS_CORES, chip.cores, |c| match c.saving {
            0 => words::OVERVIEW_CORES.with(&[&c.all.to_string(), &c.threads.to_string()]),
            saving => words::SYS_HYBRID.with(&[
                &(c.all - saving).to_string(),
                &saving.to_string(),
                &c.threads.to_string(),
            ]),
        })];
        facts.extend(chip.base.map(|n| Row::of(words::SYS_BASE, gigahertz(n))));
        if let Some(info) = info {
            facts.extend(told(&info.caches));
            facts.extend(told(&info.cpu));
        }
        sheet.rows(words::SYS_FACTS.text(), facts);
        sheet.rows(
            words::SYS_NOW.text(),
            vec![
                row(words::USAGE, cpu.all, percent),
                row(words::SYS_CLOCK, cpu.clock, gigahertz),
                row(words::TEMPERATURE, cpu.warmth, degrees),
            ],
        );
        if let Some(info) = info {
            sheet.names(words::SYS_ISA, &info.isa);
        }
    }

    fn memory(&self, sheet: &mut Sheet) {
        let now = self.hub.memory.shown(self.now);
        let ram = self.inventory.map(|i| &i.ram);
        let total = ram.and_then(|r| r.total);
        let sticks: Vec<_> = ram.iter().flat_map(|r| r.used()).collect();
        let kind = sticks.first().map_or("", |s| s.kind);
        let speed = sticks.iter().filter_map(|s| s.set).min();
        if let Some(size) = total.or(now.value().map(|m| m.total)) {
            sheet.title = format!("{} {kind}", bytes(size as f64))
                .trim_end()
                .to_owned()
                .into();
        }
        if !sticks.is_empty() {
            let count = words::SYS_STICKS.with(&[&sticks.len().to_string()]);
            sheet.subtitle = match speed {
                Some(speed) => detail(&count, &format!("{speed} MT/s")),
                None => count,
            };
        }
        if let Shown::Value(m) = now {
            let used = m.total.saturating_sub(m.available);
            for (label, size) in [
                (words::MEMORY_USED, used),
                (words::MEMORY_FREE, m.available),
                (words::COMMITTED, m.committed),
            ] {
                let text = bytes(size as f64);
                sheet.figures.push(Figure::apart(label, &text));
            }
        }
        if let Some(ram) = ram.filter(|r| !r.slots.is_empty()) {
            let slots = ram.slots.iter().enumerate().map(|(n, slot)| {
                let size = slot.size.map(|n| bytes(n as f64));
                let size = size.or_else(|| slot.is_used.then(|| words::UNAVAILABLE.text()));
                let number = (n + 1).to_string();
                let place = slot.place.clone();
                (
                    size,
                    place.unwrap_or_else(|| words::SYS_SLOT.with(&[&number])),
                )
            });
            sheet.drawn = Some(Drawn::Slots(slots.collect()));
        }
        // What was paid for and is not used: as a rule it only has to be switched on in the firmware.
        let rated = sticks.iter().filter_map(|s| s.sold()).min();
        if let (Some(rated), Some(set)) = (rated, speed) {
            if set < rated {
                let text = words::SYS_SLOW_RAM.with(&[&rated.to_string(), &set.to_string()]);
                sheet.note = Some(text);
            }
        }
        let mut facts = Vec::new();
        facts.extend(total.map(|n| Row::of(words::SYS_INSTALLED, bytes(n as f64))));
        facts.push(row(words::SYS_USABLE, now, |m| bytes(m.total as f64)));
        if let Some(ram) = ram {
            facts.extend(
                ram.most
                    .map(|n| Row::of(words::SYS_MOST_RAM, bytes(n as f64))),
            );
            if !ram.slots.is_empty() {
                let count = [sticks.len(), ram.slots.len()].map(|n| n.to_string());
                let text = words::SYS_POPULATED.with(&[&count[0], &count[1]]);
                facts.push(Row::of(words::SYS_SLOTS, text));
            }
        }
        sheet.rows(words::SYS_SPACE.text(), facts);
        let used = now.map(|m| {
            let used = m.total.saturating_sub(m.available) as f64;
            (used, m.total as f64)
        });
        let mut is_used = row(words::MEMORY_USED, used, |(used, all)| {
            joined(out_of(used, all))
        });
        if let Shown::Value((used, all)) = used {
            is_used = is_used.with_bar(used / all.max(1.), used / all.max(1.) >= 0.9);
        }
        let mut rows = vec![
            is_used,
            row(words::MEMORY_FREE, now, |m| bytes(m.available as f64)),
            row(words::COMMITTED, now, |m| {
                joined(out_of(m.committed as f64, m.limit as f64))
            }),
        ];
        rows.extend(self.inventory.iter().flat_map(|i| told(&i.memory)));
        sheet.rows(words::SYS_NOW.text(), rows);
        for (n, stick) in sticks.iter().enumerate() {
            let number = (n + 1).to_string();
            let place = stick.place.clone();
            let title = place.unwrap_or_else(|| words::SYS_SLOT.with(&[&number]));
            sheet.rows(title, told(&stick.rows).collect());
        }
    }

    fn card(&self, sheet: &mut Sheet) {
        let cards = self.cards();
        let Shown::Value(all) = &cards else {
            let why = row(words::CARD, cards, |_| SharedString::default());
            sheet.rows(words::SYS_NOW.text(), vec![why]);
            // What is written of their drivers does not depend on it.
            for (name, rows) in self.inventory.iter().flat_map(|info| &info.cards) {
                let title = detail(&tidy(name), &words::SYS_DRIVER_GROUP.text());
                sheet.rows(title, told(rows).collect());
            }
            return;
        };
        let Some(main) = all.first() else {
            sheet.subtitle = words::NO_CARD.text();
            return;
        };
        sheet.title = main.name.clone();
        let driver = self.driver_of(&main.name);
        let version = driver.and_then(|rows| {
            let version = words::SYS_DRIVER.text();
            let (_, text) = rows.iter().find(|(label, _)| *label == version)?;
            Some(words::SYS_DEVICE_DRIVER.with(&[text]))
        });
        let what: Vec<SharedString> = which(main).into_iter().chain(version).collect();
        sheet.subtitle = what.join(" \u{b7} ").into();
        let load = main.shown;
        let sensors = load.and_then(|l| l.sensors).value().unwrap_or_default();
        for (label, text) in [
            (words::SYS_VRAM, main.memory().map(|n| bytes(n as f64))),
            (words::TEMPERATURE, sensors.temperature.map(degrees)),
            (words::CLOCK, sensors.clock.map(megahertz)),
        ] {
            sheet
                .figures
                .extend(text.map(|text| Figure::apart(label, &text)));
        }
        if let Some((_, now, _)) = self.link_of(&main.name) {
            sheet.figures.push(Figure::apart(words::SYS_LINK, now));
        }
        let many = all.len() > 1;
        for card in all {
            let title = |word: Word| match many {
                true => detail(&card.name, &word.text()),
                false => word.text(),
            };
            sheet.rows(title(words::SYS_NOW), self.card_now(card));
            let mut most = Vec::new();
            let sensors = card.shown.and_then(|l| l.sensors).value();
            let sensors = sensors.unwrap_or_default();
            most.extend(sensors.hottest.map(|n| Row::of(words::SYS_HOT, degrees(n))));
            most.extend(
                sensors
                    .fastest
                    .map(|n| Row::of(words::SYS_MAX_CLOCK, megahertz(n))),
            );
            if let Some((_, now, limit)) = self.link_of(&card.name) {
                most.push(Row::of(words::SYS_PCIE, now.clone()));
                if !limit.is_empty() {
                    most.push(Row::of(words::SYS_PCIE_MAX, limit.clone()));
                }
            }
            sheet.rows(title(words::SYS_LIMITS), most);
            let rows = self.driver_of(&card.name);
            let rows = rows.iter().flat_map(|rows| told(rows)).collect();
            sheet.rows(title(words::SYS_DRIVER_GROUP), rows);
        }
    }

    fn driver_of(&self, name: &str) -> Option<&'a Rows> {
        let all = &self.inventory?.cards;
        all.iter()
            .find(|(of, _)| tidy(of) == name)
            .map(|(_, rows)| rows)
    }

    fn card_now(&self, card: &Card<'_>) -> Vec<Row> {
        let Shown::Value(load) = card.shown else {
            return vec![row(words::BATTERY_STATE, card.shown, |_| {
                SharedString::default()
            })];
        };
        let mut rows = Vec::new();
        rows.extend(which(card).map(|text| Row::of(words::DISK_KIND, text)));
        rows.push(row(words::USAGE, load.usage, percent));
        for (of, usage) in &load.engines {
            rows.push(row(engine(*of), *usage, percent));
        }
        for (label, used, most) in [
            (words::DEDICATED, load.dedicated, load.about.dedicated),
            (words::SHARED, load.shared, load.about.shared),
        ] {
            let row = match most.filter(|n| *n > 0) {
                Some(most) => Row::of(label, joined(out_of(used as f64, most as f64)))
                    .with_bar(used as f64 / most as f64, false),
                None => Row::of(label, bytes(used as f64)),
            };
            rows.push(row);
        }
        let sensors = match load.sensors {
            Shown::Value(sensors) => sensors,
            other => {
                rows.push(row(words::SYS_SENSORS, other, |_| SharedString::default()));
                return rows;
            }
        };
        rows.push(row(words::TEMPERATURE, said(sensors.temperature), degrees));
        for (label, text) in [
            (words::CARD_CLOCK, sensors.clock.map(megahertz)),
            (
                words::SYS_GPU_MEMORY_CLOCK,
                sensors.memory_clock.map(megahertz),
            ),
            (
                words::SYS_FAN,
                sensors.fan.map(|n| format!("{n} RPM").into()),
            ),
            (words::SYS_POWER_SHARE, sensors.power.map(percent)),
        ] {
            rows.extend(text.map(|text| Row::of(label, text)));
        }
        rows
    }

    fn display(&self, sheet: &mut Sheet) {
        let Some(info) = self.inventory else { return };
        let Some(first) = info.monitors.first() else {
            sheet.subtitle = words::UNAVAILABLE.text();
            return;
        };
        sheet.title = first.name.clone();
        sheet.subtitle = match info.monitors.len() {
            1 => first.link.into(),
            n => words::SYS_SCREENS.with(&[&n.to_string()]),
        };
        if let Some(inches) = first.inches {
            let inches = format!("{inches:.1}");
            let unit = words::SYS_INCHES.text();
            sheet
                .figures
                .push(Figure::new(words::SYS_SIZE, inches, unit));
        }
        if let Some(size) = &first.size {
            sheet
                .figures
                .push(Figure::new(words::SYS_RESOLUTION, size.clone(), ""));
        }
        if let Some(rate) = &first.rate {
            sheet.figures.push(Figure::apart(words::SYS_RATE, rate));
        }
        for monitor in &info.monitors {
            sheet.rows(monitor.name.clone(), told(&monitor.rows).collect());
        }
    }

    /// The size of all disks together, and how many say it. Why, if none of them does. Without a disk it is nothing.
    pub fn stored(&self) -> Shown<(u64, usize)> {
        self.disks().and_then(|disks| {
            let sizes: Vec<_> = disks.iter().map(|d| d.and_then(|d| d.size)).collect();
            if sizes.contains(&Shown::Reading) {
                return Shown::Reading;
            }
            let known = sizes.iter().filter_map(|size| size.value());
            let (total, count) = known.fold((0, 0), |(all, n), size| (all + size, n + 1));
            match sizes.first() {
                Some(first) if count == 0 => first.map(|_| (0, 0)),
                _ => Shown::Value((total, count)),
            }
        })
    }

    /// What is beside their size: which they are, or of how many it is, where some do not say theirs.
    fn stored_of(&self, count: usize) -> SharedString {
        let all = self.disks().value().map_or(0, |all| all.len());
        match count == all {
            true => self.disks_are(),
            false => words::SYS_DISKS_SOME.with(&[&count.to_string(), &all.to_string()]),
        }
    }

    /// Such as two NVMe solid state drives, if they are all alike.
    pub fn disks_are(&self) -> SharedString {
        let disks = self.disks().value().unwrap_or_default();
        let count = disks.len().to_string();
        let is = |d: &Shown<&Disk>| {
            let d = d.value()?;
            Some((d.bus.and_then(bus)?, d.kind.value()?))
        };
        let first = disks.first().and_then(is);
        match first.filter(|_| disks.iter().all(|d| is(d) == first)) {
            Some((bus, of)) => words::SYS_DISKS_ALIKE.with(&[&count, bus, &kind(of)]),
            None => words::SYS_DISKS.with(&[&count]),
        }
    }

    fn storage(&self, sheet: &mut Sheet) {
        let disks = self.hub.disks(self.now);
        let stored = self.stored().value().filter(|(_, count)| *count > 0);
        if let Some((total, _)) = stored {
            sheet.title = bytes(total as f64);
        }
        let Shown::Value(disks) = disks else {
            let why = row(words::DISK, disks, |_| SharedString::default());
            return sheet.rows(words::SYS_NOW.text(), vec![why]);
        };
        if disks.is_empty() {
            sheet.subtitle = words::NO_DISK.text();
            return;
        }
        sheet.subtitle = match stored {
            Some((_, count)) => self.stored_of(count),
            None => self.disks_are(),
        };
        let volumes = self.hub.volumes(self.now).value().unwrap_or_default();
        let mut placed = vec![false; volumes.len()];
        for (n, disk) in disks.iter().enumerate() {
            let number = (n + 1).to_string();
            let Shown::Value(of) = disk.shown else {
                let why = row(words::BATTERY_STATE, disk.shown, |_| {
                    SharedString::default()
                });
                sheet.rows(words::SYS_DRIVE.with(&[&number]), vec![why]);
                continue;
            };
            let name = of.name.as_ref().value().map(|n| product(n, self.names));
            let mut rows = vec![row(words::DISK_SIZE, of.size, |n| bytes(n as f64))];
            if name.is_none() {
                rows.push(row(words::OWN_MODEL, of.name.as_ref(), |_| {
                    SharedString::default()
                }));
            }
            rows.push(row(words::DISK_KIND, of.kind, kind));
            rows.extend(of.bus.and_then(bus).map(|b| Row::of(words::SYS_LINK, b)));
            if let Some(revision) = of.revision.as_ref().filter(|r| !r.is_empty()) {
                let text = product(revision, self.names);
                rows.push(Row::of(words::SYS_FIRMWARE, text));
            }
            rows.push(row(words::TEMPERATURE, of.temperature, |t| degrees(t.now)));
            if let Some(at) = of.temperature.value().and_then(|t| t.warning) {
                rows.push(Row::of(words::SYS_WARNING, degrees(at)));
            }
            rows.push(row(words::ACTIVE, of.active, percent));
            rows.push(row(words::DISK_READ, of.read, bytes_a_second));
            rows.push(row(words::DISK_WRITTEN, of.written, bytes_a_second));
            for (n, volume) in volumes.iter().enumerate() {
                let on = self.hub.disks_of(volume.of).unwrap_or_default();
                if on.contains(disk.of) {
                    placed[n] = true;
                    rows.push(Self::drive(volume).row());
                }
            }
            let title = name.unwrap_or_else(|| words::SYS_DRIVE.with(&[&number]));
            sheet.rows(title, rows);
        }
        let others = volumes.iter().zip(&placed).filter(|(_, is)| !**is);
        let others = others.map(|(volume, _)| Self::drive(volume).row());
        sheet.rows(words::VOLUMES.text(), others.collect());
    }

    fn system(&self, sheet: &mut Sheet) {
        sheet.title = self.windows();
        let up = windows::minutes();
        sheet.subtitle = detail(&self.version(), &uptime(up));
        let mut rows = vec![
            Row::of(words::SYS_OS_EDITION, self.windows()),
            Row::of(words::SYS_RELEASE, self.version()),
            Row::of(words::SYS_BUILD, self.build()),
            Row::of(words::SYS_BITS, "x64"),
            Row::of(words::UP, uptime(up)),
        ];
        let Some(info) = self.inventory else {
            return sheet.rows(words::SYS_RELEASE.text(), rows);
        };
        rows.extend(told(&info.system));
        sheet.rows(words::SYS_RELEASE.text(), rows);
        let tpm = info.tpm.clone();
        let mut secure = vec![
            Row::shown(words::SYS_SECURE, said(info.is_secure).map(on)),
            Row::shown(words::SYS_TPM, said(tpm)),
        ];
        secure.extend(told(&info.secure));
        sheet.rows(words::SYS_SAFETY.text(), secure);
        sheet.told(words::SYS_FEATURES, &info.features);
        let mut power: Vec<Row> = told(&info.power).collect();
        if let Shown::Value(Some(battery)) = self.hub.battery.shown(self.now) {
            let left = row(words::BATTERY_LEFT, battery.percent, |n| {
                format!("{n}%").into()
            });
            power.insert(0, left);
        }
        sheet.rows(words::SYS_POWER.text(), power);
        sheet.told(words::SYS_LOOKS, &info.looks);
        sheet.names(words::SYS_UPDATES, &info.updates);
        let heads = [words::SYS_WHEN, words::SYS_WHAT, words::SYS_TIMES];
        for (title, rows) in [words::SYS_WINDOWS_LATELY, words::SYS_PROGRAMS_LATELY]
            .iter()
            .zip(&info.crashes)
        {
            match rows.is_empty() {
                true => {
                    let none = Row::of(words::SYS_LATELY, words::SYS_NOTHING_LATELY.text());
                    sheet.rows(title.text(), vec![none]);
                }
                false => sheet.table(title.text(), &heads, rows.clone()),
            }
        }
    }

    fn board(&self, sheet: &mut Sheet) {
        sheet.title = self.board_name();
        let bios = self.bios();
        if !bios.is_empty() {
            sheet.subtitle = format!("BIOS {bios}").into();
        }
        let mut rows = vec![
            Row::of(words::OWN_MODEL, self.board_name()),
            Row::of(words::SYS_BIOS_VERSION, bios),
        ];
        if let Some(info) = self.inventory {
            rows.extend(told(&info.board));
            rows.extend(info.boot.clone().map(|b| Row::of(words::SYS_BOOT, b)));
            sheet.rows(words::OVERVIEW_BOARD.text(), rows);
            return sheet.told(words::SYS_CARD_SLOTS, &info.slots);
        }
        sheet.rows(words::OVERVIEW_BOARD.text(), rows);
    }

    fn network(&self, sheet: &mut Sheet) {
        let now = self.hub.network.shown(self.now);
        if let Some(info) = self.inventory {
            if let Some(first) = info.adapters.first() {
                sheet.title = first.name.clone();
                sheet.subtitle = match first.is_wireless {
                    true => words::SYS_WIRELESS,
                    false => words::SYS_WIRED,
                }
                .text();
                if let Some(speed) = first.speed {
                    let text = hardware::bits(speed);
                    let figure = Figure::apart(words::SYS_LINK_SPEED, &text);
                    sheet.figures.push(figure);
                }
            } else {
                sheet.subtitle = words::SYS_NO_LINK.text();
            }
            if let Shown::Value(all) = now {
                for (label, sum) in [(words::RECEIVED, all.received), (words::SENT, all.sent)] {
                    let text = sum.sum.value().map(bits_a_second);
                    sheet
                        .figures
                        .extend(text.map(|text| Figure::apart(label, &text)));
                }
            }
            for adapter in &info.adapters {
                let mut rows: Vec<Row> = told(&adapter.rows).collect();
                let each = now.value().map_or(&[][..], |n| &n.each);
                let name = |n: &&crate::metrics::computer::Network| {
                    product(&n.kind, self.names) == adapter.name
                };
                if let Some(of) = each.iter().find(name) {
                    rows.push(row(words::RECEIVED, of.received, bits_a_second));
                    rows.push(row(words::SENT, of.sent, bits_a_second));
                }
                if rows.is_empty() {
                    rows.push(Row::of(words::BATTERY_STATE, words::SYS_LINKED.text()));
                }
                sheet.rows(adapter.name.clone(), rows);
            }
            return sheet.names(words::SYS_INACTIVE, &info.unused_adapters);
        }
        if !matches!(now, Shown::Value(_)) {
            let why = row(words::NETWORK, now, |_| SharedString::default());
            sheet.rows(words::SYS_NOW.text(), vec![why]);
        }
    }

    fn devices(&self, sheet: &mut Sheet) {
        let Some(info) = self.inventory else { return };
        sheet.subtitle = words::SYS_PERIPHERAL_NOTE.text();
        for (label, names) in &info.peripherals {
            sheet.groups.push(Group {
                title: label.clone(),
                body: super::model::Body::Names(names.clone()),
            });
        }
    }

    fn software(&self, sheet: &mut Sheet) {
        let Some(info) = self.inventory else { return };
        sheet.told(words::SYS_TOOLS, &info.tools);
        sheet.told(words::SYS_DESK, &info.software);
    }

    fn programs(&self, sheet: &mut Sheet) {
        let Some(info) = self.inventory else { return };
        let count = [&info.programs, &info.packages].map(|all| all.len().to_string());
        sheet.subtitle = words::SYS_PROGRAMS_ARE.with(&[&count[0], &count[1]]);
        let heads = [
            words::SYS_NAME,
            words::SYS_VERSION,
            words::SYS_PUBLISHER,
            words::SYS_INSTALLED_ON,
        ];
        let title = words::SYS_DESKTOP_PROGRAMS.text();
        sheet.table(title, &heads, info.programs.clone());
        let title = words::SYS_APP_PACKAGES.text();
        sheet.table(title, &heads[..2], info.packages.clone());
    }

    fn drivers(&self, sheet: &mut Sheet) {
        let Some(info) = self.inventory else { return };
        let count = [info.drivers.len(), info.of_windows].map(|n| n.to_string());
        sheet.subtitle = words::SYS_DRIVERS_ARE.with(&[&count[0], &count[1]]);
        let problems = [words::SYS_DEVICE, words::SYS_CLASS, words::SYS_WHAT];
        match info.problems.is_empty() {
            true => {
                let fine = Row::of(words::BATTERY_STATE, words::SYS_NO_PROBLEMS.text());
                sheet.rows(words::SYS_PROBLEMS.text(), vec![fine]);
            }
            false => sheet.table(words::SYS_PROBLEMS.text(), &problems, info.problems.clone()),
        }
        let heads = [
            words::SYS_DEVICE,
            words::SYS_CLASS,
            words::SYS_PUBLISHER,
            words::SYS_VERSION,
            words::SYS_DAY,
        ];
        let title = words::SYS_OTHER_DRIVERS.text();
        sheet.table(title, &heads, info.drivers.clone());
    }

    fn codecs(&self, sheet: &mut Sheet) {
        let Some(info) = self.inventory else { return };
        sheet.subtitle = words::SYS_API_NOTE.text();
        for (label, names) in &info.codecs {
            sheet.names(*label, names);
        }
    }

    fn sensors(&self, sheet: &mut Sheet) {
        let mut rows = Vec::new();
        let cpu = self.hub.processors.shown(self.now);
        rows.push(row(
            words::SYS_CPU_TEMP,
            cpu.and_then(|c| c.warmth),
            degrees,
        ));
        for card in self.cards().value().unwrap_or_default() {
            let warmth = card.shown.and_then(|l| l.sensors);
            let warmth = warmth.and_then(|s| said(s.temperature));
            rows.push(Row {
                label: card.name.clone(),
                ..row(words::TEMPERATURE, warmth, degrees)
            });
        }
        for (n, disk) in self.disks().value().unwrap_or_default().iter().enumerate() {
            let name = disk.value().and_then(|d| d.name.as_ref().value());
            let name = name.map(|name| product(name, self.names));
            let name = name.unwrap_or_else(|| words::SYS_DRIVE.with(&[&(n + 1).to_string()]));
            let warmth = disk.and_then(|d| d.temperature);
            rows.push(Row {
                label: name,
                ..row(words::TEMPERATURE, warmth, |t| degrees(t.now))
            });
        }
        sheet.rows(words::TEMPERATURE.text(), rows);
        let Some(info) = self.inventory else { return };
        sheet.told(words::SYS_OTHER_SENSORS, &info.sensors);
        let links = info
            .links
            .iter()
            .map(|(name, now, most)| vec![name.clone(), now.clone(), most.clone()]);
        let heads = [words::SYS_DEVICE, words::SYS_PCIE, words::SYS_PCIE_MAX];
        sheet.table("PCIe".into(), &heads, links.collect());
    }

    fn running(&self, sheet: &mut Sheet) {
        if let Some(info) = self.inventory {
            let heads = [
                words::SYS_NAME,
                words::BATTERY_STATE,
                words::SYS_FOR,
                words::SYS_FILE,
            ];
            let title = words::STARTUP.text();
            sheet.table(title, &heads, info.startup.clone());
            let heads = [
                words::SYS_NAME,
                words::SYS_OWN_NAME,
                words::BATTERY_STATE,
                words::SYS_START,
            ];
            let others = info.other_services.to_string();
            let title = words::SYS_SERVICES_ARE.with(&[&others]);
            sheet.table(title, &heads, info.services.clone());
        }
        let lacking = match self.programs {
            Some(Shown::Value(_)) => None,
            Some(of) => Some(row(words::SYS_PROGRAM, of, |_| SharedString::default())),
            None => Some(Row::of(words::SYS_PROGRAM, words::SYS_NOT_READ.text())),
        };
        if let Some(lacking) = lacking {
            sheet.rows(words::SYS_BUSY.text(), vec![lacking]);
        }
        if let Some(Shown::Value(of)) = self.programs {
            let heads = [
                words::SYS_PROGRAM,
                words::SYS_COUNT,
                words::PROCESSOR,
                words::MEMORY,
            ];
            let count = of.all.len().to_string();
            let title = words::SYS_BUSIEST.with(&[&count]);
            let rows = super::running::programs(of, self.names);
            sheet.table(title, &heads, rows);
        }
    }
}

/// What is not said is not provided.
fn said<T>(of: Option<T>) -> Shown<T> {
    of.map_or(Shown::Unavailable(Lack::NotProvided), Shown::Value)
}

fn which(card: &Card<'_>) -> Option<SharedString> {
    Some(match card.is_separate()? {
        true => words::SYS_DISCRETE.text(),
        false => words::SYS_INTEGRATED.text(),
    })
}

fn joined((number, rest): (SharedString, SharedString)) -> SharedString {
    format!("{number} {rest}").into()
}

/// What is above everything: the few things that say which computer this is.
#[derive(Debug)]
pub struct Home {
    pub title: SharedString,
    pub subtitle: SharedString,
    pub processor: Wide,
    pub card: Wide,
    pub memory: Large,
    pub storage: Large,
    pub display: Large,
    /// What is smaller: its section, name, what it is and what there is to add.
    pub others: Vec<Other>,
}

pub type Other = (Section, SharedString, SharedString, SharedString);

#[derive(Debug, Default)]
pub struct Wide {
    pub name: SharedString,
    pub about: SharedString,
    pub figures: Vec<Figure>,
}

#[derive(Debug, Default)]
pub struct Large {
    pub number: SharedString,
    pub unit: SharedString,
    pub about: SharedString,
    /// What is used and what is left of it, with the share, and whether that is little.
    pub bars: Vec<(SharedString, SharedString, f64, bool)>,
    pub rows: Vec<(SharedString, SharedString)>,
}

impl Readings<'_> {
    pub fn home(&self) -> Home {
        Home {
            title: self.windows(),
            subtitle: detail(&self.version(), &uptime(windows::minutes())),
            processor: self.home_processor(),
            card: self.home_card(),
            memory: self.home_memory(),
            storage: self.home_storage(),
            display: self.home_display(),
            others: self.home_others(),
        }
    }

    fn home_processor(&self) -> Wide {
        let cpu = self.hub.processors.shown(self.now);
        let Shown::Value(cpu) = cpu else {
            let why = row(words::PROCESSOR, cpu, |_| SharedString::default());
            return Wide {
                name: why.text,
                about: why.why.unwrap_or_default(),
                ..Wide::default()
            };
        };
        let name = self.own(&cpu.chip.name);
        let cores = cpu.chip.cores.value();
        let mut figures = Vec::new();
        if let Some(cores) = cores {
            figures.push(Figure::new(words::CORES, cores.all.to_string(), ""));
            let threads = cores.threads.to_string();
            figures.push(Figure::new(words::THREAD_COUNT, threads, ""));
        }
        let base = cpu.chip.base.map(gigahertz);
        figures.extend(base.map(|text| Figure::apart(words::SYS_BASE, &text)));
        let hybrid = cores.filter(|c| c.saving > 0).map(|c| {
            let fast = (c.all - c.saving).to_string();
            words::SYS_TWO_KINDS.with(&[&fast, &c.saving.to_string()])
        });
        let usage = || {
            let text = cpu.all.value().map(percent)?;
            Some(words::SYS_USED_NOW.with(&[&text]))
        };
        Wide {
            name: match name.is_empty() {
                true => words::UNAVAILABLE.text(),
                false => tidy(&name).into(),
            },
            about: hybrid.or_else(usage).unwrap_or_default(),
            figures,
        }
    }

    fn home_card(&self) -> Wide {
        let cards = self.cards();
        let Shown::Value(all) = cards else {
            let why = row(words::CARD, cards, |_| SharedString::default());
            return Wide {
                name: why.text,
                about: why.why.unwrap_or_default(),
                ..Wide::default()
            };
        };
        let Some(main) = all.first() else {
            return Wide {
                name: words::NO_CARD.text(),
                ..Wide::default()
            };
        };
        let sensors = main.shown.and_then(|l| l.sensors).value();
        let sensors = sensors.unwrap_or_default();
        let mut figures = Vec::new();
        for (label, text) in [
            (words::SYS_VRAM, main.memory().map(|n| bytes(n as f64))),
            (words::SYS_MAX_CLOCK, sensors.fastest.map(megahertz)),
        ] {
            figures.extend(text.map(|text| Figure::apart(label, &text)));
        }
        if let Some((_, _, most)) = self.link_of(&main.name) {
            if let Some(most) = most.strip_prefix("PCIe ") {
                figures.push(Figure {
                    label: "PCIe".into(),
                    number: most.to_owned().into(),
                    unit: SharedString::default(),
                });
            }
        }
        let others: Vec<&str> = all.iter().skip(1).map(|c| &*c.name).collect();
        Wide {
            name: main.name.clone(),
            about: match others.is_empty() {
                true => which(main).unwrap_or_default(),
                false => words::SYS_ALSO.with(&[&others.join(" \u{b7} ")]),
            },
            figures,
        }
    }

    fn home_memory(&self) -> Large {
        let shown = self.hub.memory.shown(self.now);
        let now = shown.value();
        let ram = self.inventory.map(|i| &i.ram);
        let total = ram.and_then(|r| r.total).or(now.map(|m| m.total));
        let Some(total) = total else {
            let why = row(words::MEMORY, shown, |_| SharedString::default());
            return Large {
                unit: why.text,
                about: why.why.unwrap_or_default(),
                ..Large::default()
            };
        };
        // What is built in is a whole number, and what Windows has of it is not.
        let text = bytes(total as f64).replace(".0 ", " ");
        let (number, unit) = apart(&text);
        let mut about: Vec<SharedString> = Vec::new();
        let sticks: Vec<_> = ram.iter().flat_map(|r| r.used()).collect();
        if let Some(first) = sticks.first() {
            about.extend(Some(first.kind.into()).filter(|k: &SharedString| !k.is_empty()));
            let speed = sticks.iter().filter_map(|s| s.set).min();
            about.extend(speed.map(|n| format!("{n} MT/s").into()));
            about.push(words::SYS_STICKS.with(&[&sticks.len().to_string()]));
        }
        let bar = now.map(|m| {
            let used = m.total.saturating_sub(m.available);
            let share = used as f64 / (m.total as f64).max(1.);
            (
                words::SYS_USED.with(&[&bytes(used as f64)]),
                words::SYS_AVAILABLE.with(&[&bytes(m.available as f64)]),
                share,
                share >= 0.9,
            )
        });
        Large {
            number,
            unit,
            about: about.join(" \u{b7} ").into(),
            bars: bar.into_iter().collect(),
            rows: Vec::new(),
        }
    }

    fn home_storage(&self) -> Large {
        let drives = self.drives();
        let bar = |drive: &Drive| {
            let (share, is_low) = drive.used()?;
            let free = bytes(drive.free.value()? as f64);
            Some((
                format!("{}:", drive.letter).into(),
                words::SYS_LEFT_OVER.with(&[&free]),
                share,
                is_low,
            ))
        };
        let mut bars: Vec<(SharedString, SharedString, f64, bool)> =
            drives.iter().filter_map(bar).collect();
        // Of many, the ones with the least left.
        if bars.len() > 2 {
            bars.sort_by(|a, b| b.2.total_cmp(&a.2));
            bars.truncate(2);
            bars.sort_by(|a, b| a.0.cmp(&b.0));
        }
        let stored = self.stored();
        let Shown::Value((total, count @ 1..)) = stored else {
            let none = SharedString::default();
            let why = row(words::DISK, stored, |_| words::NO_DISK.text());
            return Large {
                number: none.clone(),
                unit: why.text,
                about: why.why.unwrap_or(none),
                bars,
                rows: Vec::new(),
            };
        };
        let (number, unit) = apart(&bytes(total as f64));
        Large {
            number,
            unit,
            about: self.stored_of(count),
            bars,
            rows: Vec::new(),
        }
    }

    fn home_display(&self) -> Large {
        let Some(info) = self.inventory else {
            return Large {
                unit: words::READING.text(),
                ..Large::default()
            };
        };
        let Some(first) = info.monitors.first() else {
            return Large {
                unit: words::UNAVAILABLE.text(),
                ..Large::default()
            };
        };
        let size = first.size.clone().unwrap_or_default();
        let (number, unit) = match first.inches {
            Some(n) => (format!("{n:.1}").into(), words::SYS_INCHES.text()),
            None => (size.clone(), SharedString::default()),
        };
        let about: Vec<&str> = [&*first.name, first.link]
            .into_iter()
            .filter(|t| !t.is_empty())
            .collect();
        let about = about.join(" \u{b7} ");
        let mut rows = Vec::new();
        if !size.is_empty() {
            rows.push((words::SYS_RESOLUTION.text(), size));
        }
        if let Some(rate) = &first.rate {
            // 143.91 is what is sold as 144.
            let whole = rate.trim_end_matches(" Hz").parse::<f64>();
            let whole = whole.map(|n| format!("{:.0} Hz", n).into());
            rows.push((words::SYS_RATE.text(), whole.unwrap_or(rate.clone())));
        }
        Large {
            number,
            unit,
            about: match info.monitors.len() {
                1 => about.into(),
                n => words::SYS_AND_MORE.with(&[&about, &(n - 1).to_string()]),
            },
            bars: Vec::new(),
            rows,
        }
    }

    fn home_others(&self) -> Vec<Other> {
        let bios = self.bios();
        let bios = match bios.is_empty() {
            true => bios,
            false => format!("BIOS {bios}").into(),
        };
        let mut all = vec![(
            Section::Board,
            words::OVERVIEW_BOARD.text(),
            // Some have the maker's own number behind it, which the page of the board tells.
            match self.board_name() {
                name if name.ends_with(')') => match name.split_once("(MS-") {
                    Some((first, _)) => first.trim_end().to_owned().into(),
                    None => name,
                },
                name => name,
            },
            bios,
        )];
        let Some(info) = self.inventory else {
            return all;
        };
        let first = info.adapters.first();
        let net = match first.map(|a| a.is_wireless) {
            Some(true) => words::SYS_WIRELESS,
            Some(false) => words::SYS_WIRED,
            None => words::SYS_NO_LINK,
        };
        let speed = first.and_then(|a| a.speed).map(hardware::bits);
        all.push((
            Section::Network,
            words::NETWORK.text(),
            net.text(),
            speed.unwrap_or_default(),
        ));
        match self.hub.battery.shown(self.now) {
            Shown::Value(Some(battery)) => {
                let left = battery.percent.value().map(|n| format!("{n}%").into());
                let health = words::SYS_BAT_HEALTH.text();
                let health = info.power.iter().find(|(label, _)| *label == health);
                all.push((
                    Section::System,
                    words::BATTERY.text(),
                    left.unwrap_or_else(|| words::UNAVAILABLE.text()),
                    health.map(|(l, t)| detail(l, t)).unwrap_or_default(),
                ));
            }
            _ => all.push((
                Section::System,
                words::SYS_BUILD.text(),
                self.build(),
                "x64".into(),
            )),
        }
        let secure = match info.is_secure {
            Some(true) => words::SYS_SECURE_ON,
            Some(false) => words::SYS_SECURE_OFF,
            None => words::UNAVAILABLE,
        };
        let about: Vec<&str> = info.boot.iter().chain(&info.tpm).map(|t| &**t).collect();
        all.push((
            Section::System,
            words::SYS_SAFETY.text(),
            secure.text(),
            about.join(" \u{b7} ").into(),
        ));
        all
    }
}
