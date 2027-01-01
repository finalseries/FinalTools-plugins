//! What is to be said of a disk that answered so (docs/disk-health-design.md, 4). A disk is only ever called well when its
//! whole health log is there: a temperature, or that it does not expect to fail, is not enough.

use crate::ask::{Bus, Lack, Query};
use crate::nvme::{self, Health};
use crate::worker::Report;
use crate::{ask, ata};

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
    Lack(Lack),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
    pub grade: Grade,
    /// The gravest first.
    pub findings: Vec<Finding>,
    /// Only where that is the grade.
    pub unknown: Option<Unknown>,
    pub health: Option<Health>,
    /// As of [`nvme::limits`].
    pub limits: (Option<i32>, Option<i32>),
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
                limits,
            }
        }
        Bus::Sata => match data(Query::Predict) {
            None => none(Unknown::NotAsked, limits),
            Some(Err(why)) => none(Unknown::Lack(why), limits),
            Some(Ok(said)) => match ata::fails(said) {
                Some(true) => Verdict {
                    grade: Grade::Backup,
                    findings: vec![Finding::ExpectsToFail],
                    unknown: None,
                    health: None,
                    limits,
                },
                Some(false) => none(Unknown::OnlyExpects, limits),
                None => none(Unknown::Lack(Lack::Unreasonable), limits),
            },
        },
        bus @ ask::Bus::Other(_) => none(Unknown::Bus(bus), limits),
    }
}

fn none(why: Unknown, limits: (Option<i32>, Option<i32>)) -> Verdict {
    Verdict {
        grade: Grade::Unknown,
        findings: Vec::new(),
        unknown: Some(why),
        health: None,
        limits,
    }
}

fn findings(of: &Health, limits: (Option<i32>, Option<i32>)) -> Vec<Finding> {
    let warns = |bit: u8| of.warning & bit != 0;
    let least = limits.0.into_iter().chain(limits.1).min();
    let hot = of.temperature.zip(least).is_some_and(|(is, at)| is >= at);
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
}
