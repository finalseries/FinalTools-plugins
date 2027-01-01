//! What the panel is about. Nothing here waits, and nothing here asks a disk: it says what is to be asked ([`State::next`]).

use disk_smart::ask::{Found, Lack};
use disk_smart::verdict::{verdict, Grade, Unknown, Verdict};
use disk_smart::worker::{Places, Report};
use ft_plugin_guest::core::protocol::Level;
use ft_plugin_guest::core::ui::Event;
use lang::Text;

use crate::desktop::Heard;

/// As many disks are asked at the same time.
const AT_ONCE: usize = 2;

/// What a disk is called that has no name.
const UNNAMED: Text = Text::new("没有名称的硬盘", "Unnamed Disk");

/// Something that takes a while.
#[derive(Debug, PartialEq, Eq)]
pub enum Work {
    /// Which disks there are.
    Look,
    Copy(String),
}

/// A disk to ask.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub found: Found,
    pub wake: bool,
    /// The person said so.
    pub by_hand: bool,
}

pub struct State {
    /// A FinalTools that has rings has Esc for a plug-in too, and one that has stacks small cards.
    pub rings: bool,
    pub stacks: bool,
    pub looking: bool,
    /// The list could not be had: what is shown is from before.
    pub failed: bool,
    pub disks: Vec<Disk>,
    pub view: View,
    pub said: Option<(Text, Level)>,
    typed: String,
    ids: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    All,
    One(u32),
    /// Whether this one is to be asked although it sleeps.
    Wake(u32),
}

pub struct Disk {
    pub id: u32,
    pub found: Found,
    pub number: Option<u32>,
    pub letters: Vec<char>,
    pub now: Now,
    pub seen: Option<Seen>,
    /// Why there is nothing newer.
    pub trouble: Option<Trouble>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Now {
    Idle,
    Waits { wake: bool, by_hand: bool },
    Asked,
}

pub struct Seen {
    pub report: Report,
    pub verdict: Verdict,
    pub at: (u16, u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// It answered, but not so that anything can be said.
    Unknown(Unknown),
    Lack(Lack),
    Late,
    Failed,
}

impl Disk {
    fn place(&mut self, places: &Places) {
        let number = places.numbers.iter().find(|(p, _)| *p == self.found.path);
        self.number = number.map(|(_, n)| *n);
        let on = |(_, disks): &&(char, Vec<u32>)| self.number.is_some_and(|n| disks.contains(&n));
        self.letters = places.letters.iter().filter(on).map(|(l, _)| *l).collect();
    }

    /// None while it was never heard. What was seen before something went wrong does not hold any more.
    pub fn grade(&self) -> Option<Grade> {
        match (&self.trouble, &self.seen) {
            (Some(_), _) => Some(Grade::Unknown),
            (None, Some(seen)) => Some(seen.verdict.grade),
            (None, None) => None,
        }
    }

    pub fn busy(&self) -> bool {
        self.now != Now::Idle
    }

    /// Whether there is a point in asking it, and nobody does.
    pub fn may_be_asked(&self) -> bool {
        let why = self.seen.as_ref().and_then(|s| s.verdict.unknown);
        let never = matches!(why, Some(Unknown::Virtual | Unknown::Bus(_)));
        !self.busy() && (!never || self.trouble.is_some())
    }

    pub fn model(&self) -> &str {
        self.name().unwrap_or(UNNAMED.s())
    }

    /// What it says it is, or else what Windows calls it.
    fn name(&self) -> Option<&str> {
        let seen = self.seen.as_ref().map(|s| s.report.identity.model.as_str());
        let mut names = [seen.unwrap_or_default(), &self.found.name].into_iter();
        names.find(|name| !name.is_empty())
    }

    /// It sleeps, or may: only the person can have it asked.
    pub fn sleeps(&self) -> bool {
        // It may have fallen asleep after it said who it is.
        let why = match (self.trouble, &self.seen) {
            (Some(Trouble::Lack(why) | Trouble::Unknown(Unknown::Lack(why))), _) => Some(why),
            (None, Some(seen)) => match seen.verdict.unknown {
                Some(Unknown::Lack(why)) => Some(why),
                _ => None,
            },
            _ => None,
        };
        matches!(why, Some(Lack::Asleep | Lack::SleepUnknown))
    }
}

impl State {
    pub fn new(rings: bool, stacks: bool) -> State {
        State {
            rings,
            stacks,
            looking: false,
            failed: false,
            disks: Vec::new(),
            view: View::All,
            said: None,
            typed: String::new(),
            ids: 0,
        }
    }

    pub fn look(&mut self) -> Work {
        self.looking = true;
        Work::Look
    }

    /// The disks that are there now. What is known of one that was there before stays until it was asked again.
    pub fn found(&mut self, all: Result<Vec<Found>, Lack>, places: Option<&Places>) {
        self.looking = false;
        self.failed = all.is_err();
        let Ok(all) = all else { return };
        let mut before = std::mem::take(&mut self.disks);
        for found in all {
            let known = before.iter().position(|d| d.found == found);
            let mut disk = match known {
                Some(at) => before.swap_remove(at),
                None => {
                    self.ids += 1;
                    Disk {
                        id: self.ids,
                        found,
                        number: None,
                        letters: Vec::new(),
                        now: Now::Idle,
                        seen: None,
                        trouble: None,
                    }
                }
            };
            // A letter may be another disk's by now: what is not said again is not known.
            disk.place(places.unwrap_or(&Places::default()));
            if disk.now == Now::Idle {
                disk.now = Now::Waits {
                    wake: false,
                    by_hand: false,
                };
            }
            self.disks.push(disk);
        }
        self.disks
            .sort_by_key(|d| (d.number.is_none(), d.number, d.id));
        if let View::One(id) | View::Wake(id) = self.view {
            if self.disk(id).is_none() {
                self.view = View::All;
                self.said = Some((
                    Text::new("这块硬盘已经不在了", "This disk is no longer there."),
                    Level::Warning,
                ));
            }
        }
    }

    /// The next disk to ask, if one may be asked now. `held` are the controllers where somebody is asked.
    pub fn next(&mut self, held: &[&str]) -> Option<Job> {
        if held.len() >= AT_ONCE {
            return None;
        }
        // One nobody knows the controller of may be at any of them.
        let free = |d: &Disk| match d.found.controller.as_str() {
            "" => held.is_empty(),
            at => !held.contains(&at) && !held.contains(&""),
        };
        let next = self.disks.iter_mut().find_map(|d| match d.now {
            Now::Waits { wake, by_hand } if free(d) => Some((d, wake, by_hand)),
            _ => None,
        });
        let (disk, wake, by_hand) = next?;
        disk.now = Now::Asked;
        let found = disk.found.clone();
        Some(Job {
            found,
            wake,
            by_hand,
        })
    }

    pub fn heard(&mut self, job: &Job, heard: Heard, at: (u16, u16)) {
        // It may have been pulled out, and another be in its place.
        let Some(disk) = self.disks.iter_mut().find(|d| d.found == job.found) else {
            return;
        };
        disk.now = Now::Idle;
        disk.trouble = match heard {
            Heard::Read(report) => {
                let verdict = verdict(&report);
                let judged = |s: &Seen| s.verdict.grade != Grade::Unknown;
                match verdict.unknown {
                    // What was found before is not over because it could not be seen this time.
                    Some(why) if disk.seen.as_ref().is_some_and(judged) => {
                        Some(Trouble::Unknown(why))
                    }
                    _ => {
                        disk.seen = Some(Seen {
                            report,
                            verdict,
                            at,
                        });
                        None
                    }
                }
            }
            Heard::Lack(why) => Some(Trouble::Lack(why)),
            Heard::Late(_) => Some(Trouble::Late),
            Heard::Failed => Some(Trouble::Failed),
        };
    }

    pub fn copied(&mut self, done: bool) {
        self.said = Some(match done {
            true => (
                Text::new(
                    "已复制，里面没有序列号和电脑名称",
                    "Copied, without serial numbers or the name of this PC",
                ),
                Level::Info,
            ),
            false => (
                Text::new(
                    "没能复制，剪贴板正被别的程序使用，请再试一次",
                    "Couldn’t copy. Another app is using the clipboard. Try again.",
                ),
                Level::Warning,
            ),
        });
    }

    pub fn disk(&self, id: u32) -> Option<&Disk> {
        self.disks.iter().find(|d| d.id == id)
    }

    pub fn text(&self) -> &str {
        &self.typed
    }

    /// What is typed is a letter of a drive, or part of a name or of what it hangs on.
    pub fn listed(&self) -> Vec<&Disk> {
        let typed = self.typed.to_lowercase();
        let letter = typed.trim_end_matches([':', '\\']);
        let mut chars = letter.chars();
        if let (Some(c), None) = (chars.next(), chars.next()) {
            let has = |d: &&Disk| d.letters.contains(&c.to_ascii_uppercase());
            let on: Vec<_> = self.disks.iter().filter(has).collect();
            if !on.is_empty() {
                return on;
            }
        }
        let says = |d: &&Disk| {
            let seen = d.seen.as_ref();
            // In either language, whichever the panel is in.
            let bus = seen.map_or([""; 2], |s| super::words::bus(s.report.identity.bus).both());
            let name = d
                .name()
                .map_or(UNNAMED.both(), |name| [name, &d.found.name]);
            let mut all = name.into_iter().chain(bus);
            all.any(|t| t.to_lowercase().contains(&typed))
        };
        self.disks.iter().filter(says).collect()
    }

    pub fn typed(&mut self, text: &str) {
        self.typed = text.trim().into();
        if self.view == View::All {
            self.said = None;
        }
    }

    pub fn event(&mut self, event: Event) -> Option<Work> {
        self.said = None;
        match event {
            Event::RowClicked { row, .. } => self.open(key(&row)?),
            Event::RowButton { row, button, .. } => {
                let id = key(&row)?;
                match button.as_str() {
                    "open" => self.open(id),
                    "check" => self.check(id),
                    _ => {}
                }
            }
            Event::Clicked { id } => return self.act(&id),
            Event::Acted { action, .. } => return self.act(&action),
            // Enter does the first action, and the host tells that as such.
            _ => {}
        }
        None
    }

    fn act(&mut self, action: &str) -> Option<Work> {
        match (action, self.view) {
            ("again", _) if !self.looking => return Some(self.look()),
            ("first", View::All) => self.open(self.listed().first()?.id),
            ("check", View::One(id)) => self.check(id),
            ("copy", View::One(id)) => {
                let disk = self.disk(id).filter(|d| !d.busy())?;
                return Some(Work::Copy(super::words::summary(disk)));
            }
            ("back", View::One(_)) => self.view = View::All,
            ("no", View::Wake(id)) => self.view = View::One(id),
            ("yes", View::Wake(id)) => {
                self.view = View::One(id);
                self.ask(id, true);
            }
            _ => {}
        }
        None
    }

    fn open(&mut self, id: u32) {
        if self.disk(id).is_some() {
            self.view = View::One(id);
        }
    }

    fn check(&mut self, id: u32) {
        match self.disk(id) {
            Some(disk) if disk.sleeps() => self.view = View::Wake(id),
            Some(_) => self.ask(id, false),
            None => {}
        }
    }

    fn ask(&mut self, id: u32, wake: bool) {
        let disk = self.disks.iter_mut().find(|d| d.id == id);
        if let Some(disk) = disk.filter(|d| d.may_be_asked()) {
            disk.now = Now::Waits {
                wake,
                by_hand: true,
            };
        }
    }
}

pub fn row(id: u32) -> String {
    format!("disk{id}")
}

fn key(row: &str) -> Option<u32> {
    row.strip_prefix("disk")?.parse().ok()
}
