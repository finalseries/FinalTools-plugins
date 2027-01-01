//! What is to be said of a disk that answered so (docs/disk-health-design.md, 4). A disk is only ever called well when its
//! whole health log is there: a temperature, or that it does not expect to fail, is not enough.

use cdi_rules::Reading;

use crate::ask;
use crate::ask::{Bus, Lack, Query};
use crate::ata::{self, Attribute};
use crate::nvme::{self, Health};
use crate::worker::Report;

/// The one that counts most comes last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Grade {
    /// All that was to be looked at is there, and nothing was found.
    Clear,
    Unknown,
    Attend,
    Backup,
}

/// Something that was found, with the number it was found by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finding {
    /// It takes no more writes.
    ReadOnly,
    Unreliable,
    /// By its own account.
    ExpectsToFail,
    /// What is left of its spare blocks, and the least there should be, in percent, if it says so.
    SpareLow(Option<(u8, u8)>),
    /// It warns of its temperature, which may be too low as well, or has reached what it warns from.
    Temperature(Option<i32>),
    /// What it has not written yet is lost when the power goes.
    BackupFailed,
    /// A warning that has no name here, in bits.
    Other(u8),
    MediaErrors(u128),
    /// Sectors of a hard disk that could not be read again at all.
    Lost(u16),
    /// Ones it could not read, and waits to try once more.
    Waiting(u16),
    /// Bad ones that others stand in for.
    Moved(u16),
    /// In percent of what its maker expects.
    UsedUp(u8),
}

impl Finding {
    pub fn grade(self) -> Grade {
        match self {
            Finding::ReadOnly | Finding::Unreliable | Finding::ExpectsToFail => Grade::Backup,
            _ => Grade::Attend,
        }
    }
}

/// Why nothing can be said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unknown {
    /// The disk of a virtual machine: what it says is made up.
    Virtual,
    /// Nothing is known to be had from a disk on this bus.
    Bus(Bus),
    /// It was not asked, for nobody said so.
    NotAsked,
    /// It does not expect to fail, which is all it said.
    OnlyExpects,
    /// Its attributes are there, but not whether it is a hard disk or an SSD, for which they mean different things.
    Kind,
    /// Its attributes are there, and nobody knows what this maker means by them.
    Maker,
    Lack(Lack),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
    pub grade: Grade,
    /// The gravest first.
    pub findings: Vec<Finding>,
    /// Only where that is the grade.
    pub unknown: Option<Unknown>,
    /// Of NVMe.
    pub health: Option<Health>,
    /// Of SATA.
    pub sata: Option<Sata>,
    /// As of [`nvme::limits`].
    pub limits: (Option<i32>, Option<i32>),
}

/// What a disk on SATA says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sata {
    /// None when they could not be read, and there is only [`Self::standard`].
    pub attributes: Vec<Attribute>,
    /// It has platters that turn.
    pub turns: bool,
    /// How much of its life is used, in percent, if it is an SSD.
    pub used: Option<u8>,
    /// By the standard's own page, and not by what its maker is known to mean.
    pub standard: bool,
    pub reading: Reading,
}

/// What every disk has one of, for where they are shown side by side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Numbers {
    /// Only of what wears out by being written to.
    pub used: Option<u8>,
    pub temperature: Option<i32>,
    /// In bytes.
    pub written: Option<u128>,
    pub hours: Option<u128>,
}

impl Verdict {
    pub fn numbers(&self) -> Option<Numbers> {
        match (&self.health, &self.sata) {
            (Some(of), _) => Some(Numbers {
                used: Some(of.used),
                temperature: of.temperature,
                written: nvme::bytes(of.units_written),
                hours: Some(of.hours),
            }),
            (None, Some(of)) => Some(Numbers {
                used: of.used,
                temperature: of.reading.temperature,
                written: of.reading.written.map(gib),
                hours: of.reading.hours.map(Into::into),
            }),
            (None, None) => None,
        }
    }
}

/// In bytes.
pub fn gib(n: u32) -> u128 {
    u128::from(n) << 30
}

pub fn verdict(of: &Report) -> Verdict {
    let data = |query: Query| {
        let answer = of.answers.iter().find(|a| a.query == query)?;
        Some(answer.data.as_deref().map_err(|why| *why))
    };
    let limits = data(Query::Temperature).and_then(Result::ok);
    let limits = limits.map_or((None, None), nvme::limits);
    let model = of.identity.model.to_uppercase();
    let made_up = [
        "VMWARE",
        "QEMU",
        "PARALLELS",
        "VBOX",
        "VIRTUAL",
        "MSFT NVME",
    ];
    // The bus counts 14 and 15 are of disks that are files.
    if made_up.iter().any(|m| model.contains(m)) || matches!(of.identity.bus, Bus::Other(14 | 15)) {
        return none(Unknown::Virtual, limits);
    }
    match of.identity.bus {
        Bus::Nvme => {
            let all = [Query::NvmeController, Query::NvmeDisk].map(data);
            let health = all.iter().flatten().find_map(|a| nvme::health(a.ok()?));
            let Some(health) = health else {
                let why = all.iter().flatten().find_map(|a| a.err());
                return none(Unknown::Lack(why.unwrap_or(Lack::Unreasonable)), limits);
            };
            let findings = findings(&health, limits);
            // What it warns of holds, whatever else it says. To be well, all of it has to be in order.
            let whole = health.spare.is_some();
            let (grade, unknown) = match findings.first() {
                Some(first) => (first.grade(), None),
                None if whole => (Grade::Clear, None),
                None => (Grade::Unknown, Some(Unknown::Lack(Lack::Unreasonable))),
            };
            let health = Some(health);
            Verdict {
                grade,
                findings,
                unknown,
                health,
                sata: None,
                limits,
            }
        }
        Bus::Sata => {
            let Some(said) = data(Query::Predict) else {
                return none(Unknown::NotAsked, limits);
            };
            let fails = said.and_then(|s| ata::fails(s).ok_or(Lack::Unreasonable));
            let page = said
                .ok()
                .and_then(|s| ata::attributes(s).zip(s.get(4..516)));
            let turns = data(Query::Seeks).and_then(Result::ok);
            let used = data(Query::AtaStatistics(7)).and_then(Result::ok);
            let (turns, used) = (turns.and_then(ata::turns), used.and_then(ata::used));
            sata_verdict(of, fails, page, turns, used, limits)
        }
        bus @ ask::Bus::Other(_) => none(Unknown::Bus(bus), limits),
    }
}

/// `fails`: whether it expects to fail. `page`: its attributes, and the bytes they were in.
fn sata_verdict(
    of: &Report,
    fails: Result<bool, Lack>,
    page: Option<(Vec<Attribute>, &[u8])>,
    turns: Option<bool>,
    standard: Option<u8>,
    limits: (Option<i32>, Option<i32>),
) -> Verdict {
    let has_page = page.is_some();
    // Of a hard disk it means nothing.
    let standard = standard.filter(|_| turns == Some(false));
    let sata = turns.and_then(|turns| {
        let (model, firmware) = (&of.identity.model, &of.identity.firmware);
        let ssd = !turns;
        let said = page.and_then(|(attributes, page)| {
            let page = page.try_into().ok()?;
            let reading = cdi_rules::read(&cdi_rules::Disk {
                model,
                firmware,
                ssd,
                page,
            });
            // What every maker means the same by them holds without the rules.
            Some((attributes, reading.unwrap_or_default()))
        });
        // The standard's own page holds without the attributes.
        let (attributes, reading) = said.or(standard.map(|_| Default::default()))?;
        let left = reading.life.filter(|_| reading.known);
        let used = standard.or(left.filter(|_| ssd).map(|l| 100 - l));
        Some(Sata {
            attributes,
            turns,
            used,
            standard: standard.is_some(),
            reading,
        })
    });
    let mut findings = Vec::new();
    findings.extend((fails == Ok(true)).then_some(Finding::ExpectsToFail));
    let mut whole = false;
    if let Some(sata) = &sata {
        // These three are the same with every maker of hard disks. An SSD may mean anything by them.
        let sectors = |id: u8| {
            let of = sata.attributes.iter().find(|a| a.id == id && sata.turns);
            of.and_then(ata::count)
        };
        let (moved, waiting, lost) = (sectors(0x05), sectors(0xc5), sectors(0xc6));
        whole = match sata.turns {
            true => moved.is_some() && waiting.is_some() && lost.is_some(),
            false => sata.used.is_some() && !sata.attributes.is_empty(),
        };
        let some = |n: Option<u16>| n.filter(|n| *n > 0);
        findings.extend(some(lost).map(Finding::Lost));
        findings.extend(some(waiting).map(Finding::Waiting));
        findings.extend(some(moved).map(Finding::Moved));
        let temperature = sata.reading.temperature;
        findings.extend(hot(temperature, limits).then_some(Finding::Temperature(temperature)));
        findings.extend(sata.used.filter(|u| *u >= 100).map(Finding::UsedUp));
    }
    let (grade, unknown) = match (findings.first(), &sata) {
        (Some(first), _) => (first.grade(), None),
        (None, _) if fails.is_err() => (Grade::Unknown, fails.err().map(Unknown::Lack)),
        (None, _) if whole => (Grade::Clear, None),
        (None, Some(sata)) if !sata.turns && has_page => (Grade::Unknown, Some(Unknown::Maker)),
        (None, None) if has_page => (Grade::Unknown, Some(Unknown::Kind)),
        _ => (Grade::Unknown, Some(Unknown::OnlyExpects)),
    };
    Verdict {
        grade,
        findings,
        unknown,
        health: None,
        sata,
        limits,
    }
}

/// By what the disk itself takes for too much.
fn hot(temperature: Option<i32>, limits: (Option<i32>, Option<i32>)) -> bool {
    let least = limits.0.into_iter().chain(limits.1).min();
    temperature.zip(least).is_some_and(|(is, at)| is >= at)
}

fn none(why: Unknown, limits: (Option<i32>, Option<i32>)) -> Verdict {
    Verdict {
        grade: Grade::Unknown,
        findings: Vec::new(),
        unknown: Some(why),
        health: None,
        sata: None,
        limits,
    }
}

fn findings(of: &Health, limits: (Option<i32>, Option<i32>)) -> Vec<Finding> {
    let warns = |bit: u8| of.warning & bit != 0;
    let hot = hot(of.temperature, limits);
    let known = nvme::SPARE_LOW
        | nvme::TEMPERATURE
        | nvme::UNRELIABLE
        | nvme::READ_ONLY
        | nvme::BACKUP_FAILED;
    let other = of.warning & !known;
    let all = [
        (warns(nvme::READ_ONLY), Finding::ReadOnly),
        (warns(nvme::UNRELIABLE), Finding::Unreliable),
        (
            warns(nvme::SPARE_LOW) || of.spare.is_some_and(|(left, least)| left < least),
            Finding::SpareLow(of.spare),
        ),
        (of.media_errors > 0, Finding::MediaErrors(of.media_errors)),
        (warns(nvme::BACKUP_FAILED), Finding::BackupFailed),
        (
            warns(nvme::TEMPERATURE) || hot,
            Finding::Temperature(of.temperature),
        ),
        (other != 0, Finding::Other(other)),
        (of.used >= 100, Finding::UsedUp(of.used)),
    ];
    all.into_iter()
        .filter(|(is, _)| *is)
        .map(|(_, f)| f)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ask::{Answer, Identity};

    fn report(model: &str, bus: Bus, answers: Vec<(Query, Result<Vec<u8>, Lack>)>) -> Report {
        let answer = |(query, data)| Answer {
            query,
            took: 1,
            data,
        };
        Report {
            identity: Identity {
                model: model.into(),
                firmware: "1".into(),
                bus,
                removable: false,
            },
            size: None,
            answers: answers.into_iter().map(answer).collect(),
        }
    }

    fn limits(critical: u8, warning: u8) -> Vec<u8> {
        let mut of = vec![0; 40];
        (of[0], of[4], of[12]) = (40, 40, 1);
        (of[8], of[10]) = (critical, warning);
        of
    }

    /// Of a disk that is well, and then changed.
    fn log(change: impl FnOnce(&mut [u8])) -> Report {
        let mut log = vec![0; 512];
        log[1..3].copy_from_slice(&314_u16.to_le_bytes());
        (log[3], log[4], log[5]) = (100, 10, 7);
        change(&mut log);
        let limits = limits(85, 82);
        let all = vec![
            (Query::NvmeController, Ok(log)),
            (Query::Temperature, Ok(limits)),
        ];
        report("Fast One", Bus::Nvme, all)
    }

    fn found(change: impl FnOnce(&mut [u8])) -> (Grade, Vec<Finding>) {
        let of = verdict(&log(change));
        (of.grade, of.findings)
    }

    #[test]
    fn each_thing_that_is_wrong_is_found() {
        use Finding::*;
        assert_eq!(found(|_| ()), (Grade::Clear, vec![]));
        assert_eq!(found(|l| l[0] = 8), (Grade::Backup, vec![ReadOnly]));
        assert_eq!(found(|l| l[0] = 4), (Grade::Backup, vec![Unreliable]));
        assert_eq!(
            found(|l| l[0] = 2),
            (Grade::Attend, vec![Temperature(Some(41))])
        );
        assert_eq!(found(|l| l[0] = 16), (Grade::Attend, vec![BackupFailed]));
        assert_eq!(found(|l| l[0] = 96), (Grade::Attend, vec![Other(96)]));
        assert_eq!(found(|l| l[160] = 3), (Grade::Attend, vec![MediaErrors(3)]));
        let hot = |l: &mut [u8]| l[1..3].copy_from_slice(&355_u16.to_le_bytes());
        assert_eq!(found(hot), (Grade::Attend, vec![Temperature(Some(82))]));
    }

    #[test]
    fn used_up_is_no_failure_and_the_spare_may_be_as_low_as_allowed() {
        assert_eq!(found(|l| l[5] = 99).0, Grade::Clear);
        assert_eq!(
            found(|l| l[5] = 105),
            (Grade::Attend, vec![Finding::UsedUp(105)])
        );
        assert_eq!(found(|l| l[3] = 10).0, Grade::Clear);
        assert_eq!(
            found(|l| l[3] = 9),
            (Grade::Attend, vec![Finding::SpareLow(Some((9, 10)))])
        );
        // Stopped often, and long at work: that alone is nothing.
        assert_eq!(
            found(|l| (l[144], l[176], l[130]) = (200, 9, 1)).0,
            Grade::Clear
        );
    }

    #[test]
    fn the_critical_temperature_is_enough() {
        let mut of = log(|l| l[1..3].copy_from_slice(&363_u16.to_le_bytes()));
        of.answers[1].data = Ok(limits(85, 0));
        let hot = vec![Finding::Temperature(Some(90))];
        assert_eq!(verdict(&of).findings, hot);
    }

    #[test]
    fn a_field_that_cannot_be_leaves_the_warnings_and_is_never_well() {
        let of = verdict(&log(|l| l[3] = 101));
        let why = Some(Unknown::Lack(Lack::Unreasonable));
        assert_eq!((of.grade, of.unknown), (Grade::Unknown, why));
        assert!(of.health.is_some());
        let of = found(|l| (l[0], l[3]) = (8, 101));
        assert_eq!(of, (Grade::Backup, vec![Finding::ReadOnly]));
    }

    #[test]
    fn all_is_kept_and_the_gravest_is_first() {
        let (grade, all) = found(|l| (l[0], l[5], l[160]) = (8 | 1, 120, 2));
        assert_eq!(grade, Grade::Backup);
        let used = Finding::UsedUp(120);
        assert_eq!(
            all,
            [
                Finding::ReadOnly,
                Finding::SpareLow(Some((100, 10))),
                Finding::MediaErrors(2),
                used
            ]
        );
    }

    #[test]
    fn what_is_not_known_is_not_called_well() {
        let unknown = |r: Report| {
            let of = verdict(&r);
            assert_eq!((of.grade, of.findings.len()), (Grade::Unknown, 0));
            of.unknown.unwrap()
        };
        let nvme = |data| report("Fast One", Bus::Nvme, vec![(Query::NvmeController, data)]);
        assert_eq!(
            unknown(nvme(Err(Lack::Denied))),
            Unknown::Lack(Lack::Denied)
        );
        assert_eq!(
            unknown(nvme(Ok(vec![0; 512]))),
            Unknown::Lack(Lack::Unreasonable)
        );
        let mut made_up = log(|_| ());
        made_up.identity.model = "VMware Virtual NVMe Disk".into();
        assert_eq!(unknown(made_up), Unknown::Virtual);

        let sata = |all| report("Old One", Bus::Sata, all);
        assert_eq!(unknown(sata(vec![])), Unknown::NotAsked);
        let fine = vec![(Query::Predict, Ok(vec![0; 516]))];
        assert_eq!(unknown(sata(fine)), Unknown::OnlyExpects);
        let usb = Bus::Other(7);
        assert_eq!(unknown(report("Box", usb, vec![])), Unknown::Bus(usb));
    }

    #[test]
    fn a_log_of_the_disk_alone_does_as_well_and_a_sata_disk_may_expect_to_fail() {
        let mut of = log(|_| ());
        of.answers[0].query = Query::NvmeDisk;
        of.answers.insert(
            0,
            Answer {
                query: Query::NvmeController,
                took: 1,
                data: Err(Lack::NotProvided),
            },
        );
        assert_eq!(verdict(&of).grade, Grade::Clear);

        let mut said = vec![0; 516];
        said[0] = 1;
        let of = verdict(&report(
            "Old One",
            Bus::Sata,
            vec![(Query::Predict, Ok(said))],
        ));
        assert_eq!(
            (of.grade, of.findings),
            (Grade::Backup, vec![Finding::ExpectsToFail])
        );
    }

    /// A disk on SATA with these attributes: number, value and raw.
    fn sata(model: &str, turns: bool, fails: bool, all: &[(u8, u8, u32)]) -> Report {
        let mut said = vec![0; 516];
        said[0] = fails.into();
        for (i, (id, now, raw)) in all.iter().enumerate() {
            let to = &mut said[6 + 12 * i..][..12];
            (to[0], to[3], to[4]) = (*id, *now, *now);
            to[5..9].copy_from_slice(&raw.to_le_bytes());
        }
        let sum = said[4..].iter().fold(0_u8, |sum, b| sum.wrapping_add(*b));
        said[515] = sum.wrapping_neg();
        let seeks = vec![12, 0, 0, 0, 12, 0, 0, 0, turns.into(), 0, 0, 0];
        let all = vec![(Query::Predict, Ok(said)), (Query::Seeks, Ok(seeks))];
        report(model, Bus::Sata, all)
    }

    const TURNS: [(u8, u8, u32); 5] = [
        (0x05, 100, 0),
        (0x09, 80, 18000),
        (0xc2, 35, 35),
        (0xc5, 100, 0),
        (0xc6, 100, 0),
    ];

    #[test]
    fn a_hard_disk_is_judged_by_its_sectors() {
        let of = verdict(&sata("ST4000DM004", true, false, &TURNS));
        assert_eq!((of.grade, of.findings.len()), (Grade::Clear, 0));
        let numbers = of.numbers().unwrap();
        let said = (numbers.used, numbers.temperature, numbers.hours);
        assert_eq!(said, (None, Some(35), Some(18000)));

        let mut bad = TURNS;
        (bad[0].2, bad[3].2, bad[4].2) = (16, 8, 2);
        let of = verdict(&sata("ST4000DM004", true, true, &bad));
        let all = [
            Finding::ExpectsToFail,
            Finding::Lost(2),
            Finding::Waiting(8),
            Finding::Moved(16),
        ];
        assert_eq!((of.grade, of.findings), (Grade::Backup, all.to_vec()));
        // All ones is no count, and without those counts it is not well.
        for i in [0, 3, 4] {
            bad = TURNS;
            bad[i].2 = u32::MAX;
            let of = verdict(&sata("ST4000DM004", true, false, &bad));
            assert_eq!(of.unknown, Some(Unknown::OnlyExpects));
        }
        let of = verdict(&sata("ST4000DM004", true, false, &TURNS[..4]));
        assert_eq!(of.unknown, Some(Unknown::OnlyExpects));
    }

    #[test]
    fn an_ssd_is_judged_by_its_life_and_not_by_a_hard_disks_numbers() {
        let all = [
            (0x05, 100, 9),
            (0x09, 98, 9000),
            (0x0c, 99, 800),
            (0xb1, 95, 80),
            (0xb3, 100, 0),
            (0xb5, 100, 0),
            (0xb6, 100, 0),
            (0xb7, 100, 0),
            (0xbb, 100, 0),
            (0xbe, 65, 35),
            (0xc5, 100, 9),
            (0xf1, 99, 4_000_000_000),
        ];
        let model = "Samsung SSD 870 EVO 1TB";
        let of = verdict(&sata(model, false, false, &all));
        assert_eq!((of.grade, of.findings.len()), (Grade::Clear, 0));
        let said = of.sata.as_ref().unwrap();
        assert_eq!((said.used, said.standard), (Some(5), false));
        assert_eq!(of.numbers().unwrap().written, Some(gib(1907)));

        // The standard's own page goes before what the maker is known to mean.
        let mut page = vec![0; 512];
        (page[0], page[2], page[8], page[15]) = (1, 7, 104, 0xc0);
        let mut both = sata(model, false, false, &all);
        let (query, took, data) = (Query::AtaStatistics(7), 1, Ok(page));
        both.answers.push(Answer { query, took, data });
        let of = verdict(&both);
        assert_eq!(of.findings, [Finding::UsedUp(104)]);
        assert!(of.sata.unwrap().standard);
        // It holds without them, but not for a disk that turns.
        both.answers[0].data = Err(Lack::NotProvided);
        assert_eq!(verdict(&both).findings, [Finding::UsedUp(104)]);
        // Nor is it lost when there is nothing wrong with it.
        both.answers[2].data.as_mut().unwrap()[8] = 42;
        let of = verdict(&both);
        let why = Some(Unknown::Lack(Lack::NotProvided));
        assert_eq!((of.numbers().unwrap().used, of.unknown), (Some(42), why));
        both.answers[0].data = Ok(vec![0; 516]);
        let of = verdict(&both);
        let why = Some(Unknown::OnlyExpects);
        assert_eq!((of.numbers().unwrap().used, of.unknown), (Some(42), why));
        both.answers[0].data = Err(Lack::NotProvided);
        both.answers[1].data.as_mut().unwrap()[8] = 1;
        let of = verdict(&both);
        let why = Some(Unknown::Lack(Lack::NotProvided));
        assert_eq!((of.findings.len(), of.unknown), (0, why));
    }

    #[test]
    fn what_nobody_knows_the_meaning_of_is_not_judged() {
        let unknown = |of: &Report| {
            let of = verdict(of);
            (of.grade, of.unknown.unwrap())
        };
        let mut of = sata("Some SSD", false, false, &TURNS);
        assert_eq!(unknown(&of), (Grade::Unknown, Unknown::Maker));
        of.answers.pop();
        assert_eq!(unknown(&of), (Grade::Unknown, Unknown::Kind));
        let Ok(said) = &mut of.answers[0].data else {
            panic!()
        };
        said[40] ^= 1;
        assert_eq!(unknown(&of), (Grade::Unknown, Unknown::OnlyExpects));
    }
}
