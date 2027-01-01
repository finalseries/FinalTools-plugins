//! The panel over disks that are made up.

use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use disk_smart::ask::{Answer, Bus, Found, Identity, Lack, Query};
use disk_smart::verdict::{verdict, Unknown};
use disk_smart::worker::{Places, Report};
use ft_plugin_guest::core::protocol::{FromPlugin, Level, ToPlugin};
use ft_plugin_guest::core::ui::{Action, Dial, Event, Kind as Part, Node, Tree};
use ft_plugin_guest::{deliver, sent};

use super::state::{Job, State, Trouble, View, Work};
use super::{tree, words, DiskHealth};
use crate::desktop::{Desktop, Gone, Heard};

type Log = [u8; 512];

/// What one of the disks says when it is asked.
#[derive(Clone)]
enum Says {
    Report(Report),
    Lack(Lack),
    Late,
    Failed,
}

#[derive(Default)]
struct Fake {
    disks: Mutex<Vec<Found>>,
    /// Windows does not say which disks there are.
    unlisted: AtomicBool,
    places: Mutex<Places>,
    /// It takes too long to say where the disks are.
    lost: AtomicBool,
    looks: AtomicUsize,
    says: Mutex<HashMap<String, Says>>,
    /// The disk, whether it may be woken, whether the person said so.
    asked: Mutex<Vec<(String, bool, bool)>>,
    copied: Mutex<Vec<String>>,
    /// The clipboard is somebody else's.
    taken: AtomicBool,
    /// Every process that was ended is gone.
    gone: Arc<AtomicBool>,
}

impl Desktop for Fake {
    fn disks(&self) -> Result<Vec<Found>, Lack> {
        match self.unlisted.load(Ordering::Relaxed) {
            true => Err(Lack::Denied),
            false => Ok(self.disks.lock().unwrap().clone()),
        }
    }

    fn places(&self) -> (Option<Places>, Option<Gone>) {
        self.looks.fetch_add(1, Ordering::Relaxed);
        if self.lost.load(Ordering::Relaxed) {
            let gone = self.gone.clone();
            return (None, Some(Box::new(move || gone.load(Ordering::Relaxed))));
        }
        (Some(self.places.lock().unwrap().clone()), None)
    }

    fn ask(&self, found: &Found, wake: bool, by_hand: bool) -> Heard {
        let asked = (found.name.clone(), wake, by_hand);
        self.asked.lock().unwrap().push(asked);
        match self.says.lock().unwrap()[&found.name].clone() {
            Says::Report(report) => Heard::Read(report),
            Says::Lack(Lack::Asleep) if wake => Heard::Read(nvme(&found.name, 1000, |_| ())),
            Says::Lack(why) => Heard::Lack(why),
            Says::Late => {
                let gone = self.gone.clone();
                Heard::Late(Box::new(move || gone.load(Ordering::Relaxed)))
            }
            Says::Failed => Heard::Failed,
        }
    }

    fn copy(&self, text: &str) -> bool {
        self.copied.lock().unwrap().push(text.into());
        !self.taken.load(Ordering::Relaxed)
    }

    fn clock(&self) -> (u16, u16) {
        (9, 5)
    }
}

impl Fake {
    /// One more disk, on a controller of its own, with this letter.
    fn add(&self, name: &str, letter: char, says: Says) {
        let mut disks = self.disks.lock().unwrap();
        let n = disks.len() as u32;
        let path = format!(r"\\?\secret-serial-{n}");
        disks.push(Found {
            path: path.clone(),
            since: 1,
            name: name.into(),
            controller: format!("controller{n}"),
        });
        let mut places = self.places.lock().unwrap();
        places.numbers.push((path, n));
        places.letters.push((letter, vec![n]));
        self.says(name, says);
    }

    fn says(&self, name: &str, says: Says) {
        self.says.lock().unwrap().insert(name.into(), says);
    }

    fn asked(&self) -> Vec<(String, bool, bool)> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }
}

fn report(model: &str, bus: Bus, gb: u64, answers: Vec<(Query, Result<Vec<u8>, Lack>)>) -> Report {
    let took = 1;
    let answers = answers.into_iter();
    Report {
        identity: Identity {
            model: model.into(),
            firmware: "1.0".into(),
            bus,
            removable: false,
        },
        size: Some(gb * 1_000_000_000),
        answers: answers
            .map(|(query, data)| Answer { query, took, data })
            .collect(),
    }
}

/// A disk that is well, and then changed.
fn nvme(model: &str, gb: u64, change: impl FnOnce(&mut Log)) -> Report {
    let mut log = [0; 512];
    log[1..3].copy_from_slice(&314_u16.to_le_bytes());
    (log[3], log[4], log[5]) = (100, 10, 7);
    for (at, n) in [
        (32, 64_000_000_u128),
        (48, 36_000_000),
        (112, 1285),
        (128, 8632),
        (144, 42),
    ] {
        put(&mut log, at, n);
    }
    change(&mut log);
    let mut limits = vec![0; 40];
    (limits[0], limits[4], limits[12]) = (40, 40, 1);
    (limits[8], limits[10]) = (85, 82);
    let all = vec![
        (Query::NvmeController, Ok(log.to_vec())),
        (Query::Temperature, Ok(limits)),
    ];
    report(model, Bus::Nvme, gb, all)
}

fn put(log: &mut Log, at: usize, n: u128) {
    log[at..at + 16].copy_from_slice(&n.to_le_bytes());
}

fn well(model: &str) -> Says {
    Says::Report(nvme(model, 1000, |_| ()))
}

/// The plug-in as FinalTools has it, all work done at once.
struct Shown {
    plugin: DiskHealth,
    fake: Arc<Fake>,
    tree: Tree,
}

impl Shown {
    fn new(fill: impl FnOnce(&Fake)) -> Shown {
        let fake = Arc::new(Fake::default());
        fill(&fake);
        let (id, kind) = ("none".into(), Part::Divider);
        let mut shown = Shown {
            plugin: DiskHealth::with(fake.clone(), false),
            fake,
            tree: Tree {
                root: Node { id, kind },
            },
        };
        shown.open();
        shown
    }

    fn open(&mut self) {
        self.tell(ToPlugin::Open {
            api: 2,
            record: None,
            app: None,
            account: None,
            answer: None,
        });
    }

    fn tell(&mut self, message: ToPlugin) {
        deliver(&mut self.plugin, message, &[]);
        self.take();
    }

    fn take(&mut self) {
        for (message, _) in sent() {
            match message {
                FromPlugin::Ui { tree } => {
                    assert_eq!(tree.check(), Ok(()), "{tree:#?}");
                    self.tree = tree;
                }
                other => panic!("{other:?}"),
            }
        }
        let all = format!("{:?}", self.tree);
        assert!(!all.contains("secret"), "where the disk is: {all}");
    }

    fn typed(&mut self, text: &str) {
        self.tell(ToPlugin::Input { text: text.into() });
    }

    fn act(&mut self, action: &str) {
        assert!(
            self.tree.acts("actions", action),
            "{action} in {:#?}",
            self.tree
        );
        let (id, action) = ("actions".into(), action.into());
        self.tell(ToPlugin::Event {
            event: Event::Acted { id, action },
        });
    }

    /// A button of a card.
    fn press(&mut self, title: &str, button: &str) {
        let dial = self.dial(title);
        assert!(
            dial.buttons.iter().any(|b| b.id == button && b.enabled),
            "{dial:?}"
        );
        let (list, row, button) = ("disks".into(), dial.id.clone(), button.into());
        self.tell(ToPlugin::Event {
            event: Event::RowButton { list, row, button },
        });
    }

    fn dials(&self) -> Vec<&Dial> {
        ["disks", "disk"]
            .iter()
            .filter_map(|id| self.tree.find(id))
            .flat_map(|n| match &n.kind {
                Part::Dials { dials, rest, .. } => dials.iter().chain(rest).collect(),
                _ => Vec::new(),
            })
            .collect()
    }

    fn titles(&self) -> Vec<&str> {
        self.dials().iter().map(|d| d.title.as_str()).collect()
    }

    fn dial(&self, title: &str) -> &Dial {
        let all = self.dials();
        all.into_iter()
            .find(|d| d.title == title)
            .unwrap_or_else(|| panic!("{title} in {:?}", self.titles()))
    }

    fn says(&self, id: &str) -> &str {
        match self.tree.find(id).map(|n| &n.kind) {
            Some(Part::Text { text, .. }) => text,
            _ => "",
        }
    }

    /// The facts at the side.
    fn fact(&self, name: &str) -> &str {
        match self.tree.find("facts").map(|n| &n.kind) {
            Some(Part::List { rows }) => rows
                .iter()
                .find(|r| r.title == name)
                .map_or("", |r| &r.right),
            _ => "",
        }
    }

    fn action(&self, id: &str) -> &Action {
        let all = self.tree.actions().unwrap().1;
        all.iter().find(|a| a.id == id).unwrap()
    }
}

fn judged(dial: &Dial) -> &str {
    assert_eq!(dial.lines[0].left, "结论");
    &dial.lines[0].right
}

#[test]
fn a_disk_that_is_well_says_so_and_all_its_numbers() {
    let mut shown = Shown::new(|f| f.add("Fast One", 'C', well("Fast One")));
    assert_eq!(shown.says("sum"), "1 块硬盘 · 都未见告警");
    let dial = shown.dial("Fast One");
    assert_eq!((dial.value.as_str(), judged(dial)), ("7", "未见告警"));
    assert_eq!((dial.subtitle.as_str(), dial.halo), ("C: · 1 TB", None));
    // By itself, without waking anything.
    assert_eq!(shown.fake.asked(), [("Fast One".into(), false, false)]);

    shown.act("first");
    assert_eq!(shown.says("verdict"), "未见告警");
    assert!(shown.says("advice").contains("仍然要有备份"));
    assert_eq!(shown.says("about"), "09:05 检查");
    assert_eq!(shown.fact("累计写入"), "18.4 TB");
    assert_eq!(shown.fact("通电时间"), "8,632 小时");
    assert_eq!(shown.fact("固件版本"), "1.0");
    assert_eq!(shown.fact("硬盘自己的警告"), "没有");
    shown.act("back");
    assert_eq!(shown.titles(), ["Fast One"]);
}

#[test]
fn what_is_wrong_is_said_the_gravest_first() {
    let bad = nvme("Old One", 500, |l| {
        (l[0], l[5]) = (8, 255);
        put(l, 160, 3);
    });
    let mut shown = Shown::new(|f| {
        f.add("Fast One", 'C', well("Fast One"));
        f.add("Old One", 'D', Says::Report(bad));
    });
    assert_eq!(shown.says("sum"), "2 块硬盘 · 1 块尽快备份 · 1 块未见告警");
    let dial = shown.dial("Old One");
    assert_eq!((dial.level, dial.halo), (Level::Error, Some(Level::Error)));
    assert_eq!((dial.value.as_str(), dial.rings[0].value), (">254", 100));
    shown.press("Old One", "open");
    assert_eq!(shown.says("verdict"), "尽快备份");
    assert_eq!(shown.says("finding0"), "硬盘已经变成只读，不能再写入");
    assert_eq!(shown.says("finding1"), "累计有 3 次没能正确读写数据");
    assert_eq!(
        shown.says("finding2"),
        "用量已达到厂商估计的寿命（超过 254%）"
    );
    assert!(shown.says("advice").starts_with("先把重要的文件备份"));
}

#[test]
fn the_advice_fits_what_was_found() {
    let advice = |change: fn(&mut Log)| {
        let of = disk_smart::verdict::verdict(&nvme("One", 1, change));
        words::advice(&of)
    };
    assert!(advice(|l| l[5] = 100).contains("不表示硬盘已经坏了"));
    assert!(advice(|l| l[0] = 2).contains("散热"));
    assert!(advice(|l| (l[0], l[5]) = (2, 100)).contains("过几天再检查"));
    assert!(advice(|l| l[0] = 4).contains("备份到别的地方"));
}

/// A disk nothing is known of is never called well.
#[test]
fn a_disk_that_says_nothing_cannot_be_judged() {
    let usb = report("Stick", Bus::Other(7), 64, Vec::new());
    let sata = report("Turning", Bus::Sata, 4000, Vec::new());
    let mut shown = Shown::new(|f| {
        f.add("Stick", 'E', Says::Report(usb));
        f.add("Turning", 'F', Says::Report(sata));
    });
    assert_eq!(shown.says("sum"), "2 块硬盘 · 都无法判断");
    assert_eq!(shown.dial("Stick").label, "读不到健康数据");
    assert_eq!(shown.dial("Turning").label, "未检查");
    let stick = shown.dial("Stick");
    assert!(stick.rings.is_empty() && stick.buttons.iter().all(|b| b.id != "check"));
    shown.press("Stick", "open");
    assert_eq!(shown.says("verdict"), "无法判断");
    assert!(shown.says("advice").contains("USB"));
    assert!(!shown.action("check").enabled);
    shown.act("back");

    // Asked by hand, it says that it does not expect to fail. That is not enough.
    let said = vec![(Query::Predict, Ok(vec![0; 516]))];
    shown.fake.says(
        "Turning",
        Says::Report(report("Turning", Bus::Sata, 4000, said)),
    );
    shown.fake.asked();
    shown.press("Turning", "check");
    assert_eq!(shown.fake.asked(), [("Turning".into(), false, true)]);
    assert_eq!(shown.dial("Turning").label, "无法判断");
}

#[test]
fn a_disk_that_sleeps_is_only_woken_when_the_person_says_so() {
    let mut shown = Shown::new(|f| f.add("Sleeper", 'D', Says::Lack(Lack::Asleep)));
    assert_eq!(shown.dial("Sleeper").label, "休眠中");
    shown.act("again");
    assert!(shown.fake.asked().iter().all(|(_, wake, _)| !wake));

    shown.press("Sleeper", "check");
    assert_eq!(shown.says("question"), "唤醒这块硬盘来检查？");
    // Enter does the first one.
    assert_eq!(shown.tree.actions().unwrap().1[0].id, "no");
    shown.act("no");
    assert!(shown.fake.asked().is_empty());
    shown.act("check");
    shown.act("yes");
    assert_eq!(shown.fake.asked(), [("Sleeper".into(), true, true)]);
    assert_eq!(shown.says("verdict"), "未见告警");
}

#[test]
fn what_was_seen_before_is_kept_and_said_to_be_old() {
    let bad = nvme("One", 1000, |l| l[0] = 4);
    let mut shown = Shown::new(|f| f.add("One", 'C', Says::Report(bad)));
    shown.fake.says("One", Says::Failed);
    shown.act("first");
    shown.act("check");
    assert_eq!(shown.says("verdict"), "无法判断");
    assert_eq!(shown.says("trouble"), "没能开始检查，请再试一次。");
    assert_eq!(
        shown.says("finding0"),
        "上次（09:05）：硬盘报告自己的可靠性已经下降"
    );
    assert!(shown.says("advice").starts_with("先把重要的文件备份"));
    assert_eq!(shown.fact("备用空间"), "100%");
    shown.act("back");
    // No number of before on the card.
    let dial = shown.dial("One");
    assert_eq!((dial.label.as_str(), dial.value.as_str()), ("没能读取", ""));
}

#[test]
fn a_disk_that_does_not_answer_holds_its_controller_until_it_is_gone() {
    let mut shown = Shown::new(|f| f.add("Stuck", 'C', Says::Late));
    assert_eq!(shown.dial("Stuck").label, "没有回应");
    shown.fake.asked();
    shown.press("Stuck", "check");
    assert!(shown.fake.asked().is_empty());
    assert_eq!(shown.dial("Stuck").label, "等待检查");

    // Another panel has to wait for it as well.
    shown.tell(ToPlugin::Close);
    shown.open();
    assert!(shown.fake.asked().is_empty());
    shown.fake.gone.store(true, Ordering::Relaxed);
    shown.fake.says("Stuck", well("Stuck"));
    shown.typed("");
    assert_eq!(judged(shown.dial("Stuck")), "未见告警");
}

fn at(name: &str, controller: &str) -> Found {
    Found {
        path: name.into(),
        name: name.into(),
        controller: controller.into(),
        since: 1,
    }
}

fn state(all: &[Found]) -> State {
    let mut state = State::new(true, true);
    assert_eq!(state.look(), Work::Look);
    state.found(Ok(all.to_vec()), None);
    state
}

#[test]
fn two_at_once_and_one_at_a_controller() {
    let all = [at("a", "1"), at("b", "1"), at("c", "2"), at("d", "3")];
    let mut state = state(&all);
    let mut next = |held: &[&str]| state.next(held).map(|j| j.found.name);
    assert_eq!(next(&["1"]), Some("c".into()));
    assert_eq!(next(&["1", "2"]), None);
    assert_eq!(next(&["2"]), Some("a".into()));
    // One is never asked twice for one time it was wanted.
    assert_eq!(next(&["2"]), Some("b".into()));
    assert_eq!(next(&[]), Some("d".into()));
    assert_eq!(next(&[]), None);
}

/// A disk on SATA, asked by hand, with these attributes: number, value and raw.
fn sata(model: &str, gb: u64, turns: bool, all: &[(u8, u8, u32)]) -> Report {
    let mut said = vec![0; 516];
    for (i, (id, now, raw)) in all.iter().enumerate() {
        let to = &mut said[6 + 12 * i..][..12];
        (to[0], to[3], to[4]) = (*id, *now, *now);
        to[5..9].copy_from_slice(&raw.to_le_bytes());
    }
    let sum = said[4..].iter().fold(0_u8, |sum, b| sum.wrapping_add(*b));
    said[515] = sum.wrapping_neg();
    let seeks = vec![12, 0, 0, 0, 12, 0, 0, 0, turns.into(), 0, 0, 0];
    let all = vec![(Query::Predict, Ok(said)), (Query::Seeks, Ok(seeks))];
    report(model, Bus::Sata, gb, all)
}

fn hard_disk(waiting: u32) -> Report {
    let all = [
        (0x05, 100, 0),
        (0x09, 80, 18000),
        (0x0c, 100, 300),
        (0xc2, 35, 35),
        (0xc5, 100, waiting),
        (0xc6, 100, 0),
    ];
    sata("ST4000DM004", 4000, true, &all)
}

fn sata_ssd() -> Report {
    let all = [
        (0x05, 100, 0),
        (0x09, 98, 9000),
        (0x0c, 99, 800),
        (0xb1, 95, 80),
        (0xb3, 100, 0),
        (0xb5, 100, 0),
        (0xb6, 100, 0),
        (0xb7, 100, 0),
        (0xbb, 100, 0),
        (0xbe, 65, 35),
        (0xf1, 99, 4_000_000_000),
    ];
    sata("Samsung SSD 870 EVO 1TB", 1000, false, &all)
}

#[test]
fn a_hard_disk_has_no_life_that_is_used() {
    let mut shown = Shown::new(|f| f.add("Turning", 'E', Says::Report(hard_disk(8))));
    let dial = shown.dial("ST4000DM004");
    let value = (dial.value.as_str(), dial.unit.as_str(), dial.label.as_str());
    assert_eq!((value, dial.rings.len()), (("35", "°C", "温度"), 0));
    let lines: Vec<_> = dial.lines.iter().map(|l| l.right.as_str()).collect();
    assert_eq!(lines, ["需留意", "18,000 小时"]);
    shown.act("first");
    assert_eq!(shown.says("finding0"), "有 8 个扇区暂时无法稳定读取");
    assert_eq!(shown.fact("待处理的扇区"), "8 个");
    assert_eq!((shown.fact("已用寿命"), shown.fact("累计写入")), ("", ""));
    assert_eq!(shown.fact("05 重新分配扇区数"), "0");

    shown.fake.says("Turning", Says::Report(hard_disk(0)));
    shown.act("check");
    assert_eq!(shown.says("verdict"), "未见告警");
    assert!(shown.says("advice").starts_with("没有发现坏扇区"));
}

#[test]
fn an_ssd_on_sata_has_its_makers_numbers() {
    let mut shown = Shown::new(|f| f.add("Ssd", 'E', Says::Report(sata_ssd())));
    let dial = shown.dial("Samsung SSD 870 EVO 1TB");
    assert_eq!((dial.value.as_str(), judged(dial)), ("5", "未见告警"));
    shown.act("first");
    assert_eq!(shown.fact("累计写入"), "约 2 TB");
    // What a hard disk means by it is not said of an SSD.
    assert_eq!(shown.fact("已代替的坏扇区"), "");
    shown.act("copy");
    let copied = shown.fake.copied.lock().unwrap().join("");
    assert!(
        copied.contains("：80（现在 95 · 最差 95）") && copied.contains("已用寿命：5%"),
        "{copied}"
    );
}

/// The standard's own page says so, and there is nothing else of it.
#[test]
fn an_ssd_that_is_used_up_does_not_expect_to_fail() {
    let mut used = vec![0; 512];
    (used[0], used[2], used[8], used[15]) = (1, 7, 104, 0xc0);
    let mut of = sata_ssd();
    for answer in &mut of.answers {
        if answer.query == Query::Predict {
            answer.data = Err(Lack::NotProvided);
        }
    }
    of.answers.push(Answer {
        query: Query::AtaStatistics(7),
        took: 1,
        data: Ok(used),
    });
    let shown = Shown::new(|f| f.add("Ssd", 'E', Says::Report(of)));
    let dial = shown.dial("Samsung SSD 870 EVO 1TB");
    assert_eq!((dial.value.as_str(), judged(dial)), ("104", "需留意"));
}

/// Nobody knows what it hangs on: it is asked alone.
#[test]
fn a_controller_without_a_name_may_be_any() {
    let mut state = state(&[at("a", ""), at("b", "1")]);
    let mut next = |held: &[&str]| state.next(held).map(|j| j.found.name);
    assert_eq!(next(&[""]), None);
    assert_eq!(next(&["2"]), Some("b".into()));
    assert_eq!(next(&["1"]), None);
    assert_eq!(next(&[]), Some("a".into()));
}

/// Where the disks are is asked of all of them at once. When that hangs, none is asked until it is over.
#[test]
fn nobody_is_asked_while_one_of_them_does_not_say_where_it_is() {
    let mut shown = Shown::new(|f| {
        f.add("One", 'C', well("One"));
        f.lost.store(true, Ordering::Relaxed);
    });
    assert_eq!(shown.dial("One").label, "等待检查");
    shown.act("again");
    assert!(shown.fake.asked().is_empty());
    assert_eq!(shown.fake.looks.load(Ordering::Relaxed), 1);
    shown.fake.gone.store(true, Ordering::Relaxed);
    shown.fake.lost.store(false, Ordering::Relaxed);
    shown.act("again");
    assert_eq!(judged(shown.dial("One")), "未见告警");
    assert_eq!(shown.dial("One").subtitle, "C: · 1 TB");
    // A letter may be another disk's by now.
    shown.fake.lost.store(true, Ordering::Relaxed);
    shown.act("again");
    assert_eq!(shown.dial("One").subtitle, "1 TB");
}

/// It was asked by hand and expects to fail. Looked at again by itself, it is not asked that.
#[test]
fn a_warning_is_not_over_because_it_was_not_asked_again() {
    let none = || Says::Report(report("Turning", Bus::Sata, 4000, Vec::new()));
    let mut fails = vec![0; 516];
    fails[0] = 1;
    let fails = report(
        "Turning",
        Bus::Sata,
        4000,
        vec![(Query::Predict, Ok(fails))],
    );
    let mut shown = Shown::new(|f| f.add("Turning", 'D', none()));
    shown.fake.says("Turning", Says::Report(fails));
    shown.press("Turning", "check");
    let dial = shown.dial("Turning");
    let said = (dial.label.as_str(), dial.note.as_str(), dial.level);
    assert_eq!(said, ("预测会出故障", "尽快备份", Level::Error));

    shown.fake.says("Turning", none());
    shown.act("again");
    assert_eq!(shown.dial("Turning").label, "未检查");
    shown.press("Turning", "open");
    assert_eq!(shown.says("verdict"), "无法判断");
    assert!(shown.says("trouble").starts_with("没有自动检查"));
    assert_eq!(
        shown.says("finding0"),
        "上次（09:05）：硬盘预测自己很快会出故障"
    );
}

/// It said who it is, and was asleep when it was asked how it is.
#[test]
fn a_disk_that_falls_asleep_meanwhile_is_not_woken_either() {
    let slept = vec![(Query::NvmeController, Err(Lack::Asleep))];
    let slept = report("One", Bus::Nvme, 1000, slept);
    let mut shown = Shown::new(|f| f.add("One", 'C', Says::Report(slept)));
    assert_eq!(shown.dial("One").label, "休眠中");
    shown.fake.asked();
    shown.press("One", "check");
    assert_eq!(shown.says("question"), "唤醒这块硬盘来检查？");
    assert!(shown.fake.asked().is_empty());
}

#[test]
fn a_temperature_over_the_limit_is_not_said_to_be_the_disks_warning() {
    let hot = nvme("One", 1000, |l| {
        l[1..3].copy_from_slice(&356_u16.to_le_bytes())
    });
    let mut shown = Shown::new(|f| f.add("One", 'C', Says::Report(hot)));
    shown.act("first");
    assert_eq!(shown.says("finding0"), "温度异常，现在 83 °C");
    assert_eq!(shown.fact("硬盘自己的警告"), "没有");
}

/// Closed while a disk is asked: the next panel waits for that, and is told when it is over.
#[test]
fn another_panel_does_not_ask_what_is_being_asked() {
    let mut shown = Shown::new(|_| ());
    shown.fake.add("One", 'C', well("One"));
    let crew = shown.plugin.crew.clone();
    let found = shown.fake.disks.lock().unwrap()[0].clone();
    let (wake, by_hand) = (false, false);
    let job = Job {
        found: found.clone(),
        wake,
        by_hand,
    };
    let old = Arc::downgrade(shown.plugin.panel.as_ref().unwrap());
    super::lock(&crew.held).push(super::Held { found, gone: None });
    shown.tell(ToPlugin::Close);
    shown.open();
    assert_eq!(shown.dial("One").label, "等待检查");
    assert!(shown.fake.asked().is_empty());
    crew.ask(&old, &job);
    shown.take();
    assert_eq!(judged(shown.dial("One")), "未见告警");
    assert_eq!(shown.fake.asked().len(), 2);
}

#[test]
fn what_is_heard_of_a_disk_that_was_replaced_is_not_the_new_ones() {
    let old = at("a", "1");
    let new = Found {
        since: 2,
        ..old.clone()
    };
    let mut state = state(std::slice::from_ref(&old));
    let job = state.next(&[]).unwrap();
    state.found(Ok(vec![new.clone()]), None);
    // It waits for the old one's answer, for both hang on the same.
    assert_eq!(state.next(&["1"]), None);
    state.heard(&job, Heard::Read(nvme("a", 1, |_| ())), (1, 2));
    assert!(state.disks[0].seen.is_none());
    let (wake, by_hand) = (false, false);
    assert_eq!(
        state.next(&[]),
        Some(Job {
            found: new,
            wake,
            by_hand
        })
    );
}

#[test]
fn looking_again_keeps_what_is_still_there() {
    let mut shown = Shown::new(|f| {
        f.add("One", 'C', well("One"));
        f.add("Two", 'D', well("Two"));
    });
    shown.press("Two", "open");
    shown.fake.disks.lock().unwrap().pop();
    shown.tell(ToPlugin::Event {
        event: Event::Clicked { id: "again".into() },
    });
    assert_eq!(shown.titles(), ["One"]);
    assert_eq!(shown.says("sum"), "这块硬盘已经不在了");

    shown.fake.unlisted.store(true, Ordering::Relaxed);
    shown.act("again");
    assert_eq!(shown.titles(), ["One"]);
    assert!(shown
        .says("sum")
        .starts_with("没能取得硬盘清单，下面是之前的结果"));
    shown.fake.unlisted.store(false, Ordering::Relaxed);
    shown.fake.disks.lock().unwrap().clear();
    shown.act("again");
    assert_eq!(shown.says("sum"), "没有找到硬盘");
    assert!(!shown.action("first").enabled);
}

#[test]
fn what_is_typed_is_a_letter_first_and_then_a_name() {
    let mut shown = Shown::new(|f| {
        f.add("Dora", 'C', well("Dora"));
        f.add("Fast One", 'D', well("Fast One"));
    });
    for (typed, left) in [
        ("d", &["Fast One"][..]),
        ("D:\\", &["Fast One"]),
        ("dor", &["Dora"]),
        ("f", &["Fast One"]),
        ("nvme", &["Dora", "Fast One"]),
        ("", &["Dora", "Fast One"]),
    ] {
        shown.typed(typed);
        assert_eq!(shown.titles(), left, "{typed}");
    }
    shown.typed("z");
    assert!(shown.titles().is_empty());
    assert!(shown.says("sum").contains("“z”"));
}

#[test]
fn a_disk_without_a_name_is_found_in_either_language() {
    let mut shown = Shown::new(|f| {
        f.add("", 'C', well(""));
        f.add("Fast One", 'D', well("Fast One"));
    });
    for (lang, called) in [
        (lang::Lang::Zh, "没有名称的硬盘"),
        (lang::Lang::En, "Unnamed Disk"),
    ] {
        lang::with(lang, || {
            for typed in ["没有名称", "unnamed"] {
                shown.typed(typed);
                assert_eq!(shown.titles(), [called], "{typed}");
            }
            shown.typed("fast");
            assert_eq!(shown.titles(), ["Fast One"]);
        });
    }
}

#[test]
fn what_is_copied_does_not_tell_whose_disk_it_is() {
    let mut shown = Shown::new(|f| f.add("One", 'Q', well("One")));
    shown.act("first");
    shown.act("copy");
    assert!(shown.says("about").starts_with("已复制"));
    let copied = shown.fake.copied.lock().unwrap().join("");
    for part in [
        "硬盘健康：One",
        "结论：未见告警",
        "检查时间：09:05",
        "已用寿命：7%",
        "固件版本：1.0",
    ] {
        assert!(copied.contains(part), "{part} in {copied}");
    }
    for part in ["secret", "Q:", "盘符", "磁盘编号"] {
        assert!(!copied.contains(part), "{part} in {copied}");
    }
    shown.fake.taken.store(true, Ordering::Relaxed);
    shown.act("copy");
    assert!(shown.says("about").starts_with("没能复制"));
}

/// More than there are cards for, and a FinalTools that has no small ones.
#[test]
fn every_disk_is_shown_however_many_there_are() {
    let names: Vec<_> = (0..40).map(|n| format!("Disk {n}")).collect();
    let shown = Shown::new(|f| names.iter().for_each(|n| f.add(n, 'C', well(n))));
    let rows = |tree: &Tree| match tree.find("more").map(|n| &n.kind) {
        Some(Part::List { rows }) => rows.len(),
        _ => 0,
    };
    assert_eq!((shown.dials().len(), rows(&shown.tree)), (29, 11));

    let all: Vec<_> = names.iter().map(|n| at(n, n)).collect();
    let mut old = state(&all);
    old.stacks = false;
    let shown = tree::tree(&old);
    assert_eq!((shown.check(), rows(&shown)), (Ok(()), 35));
}

#[test]
fn an_older_finaltools_has_another_key_to_go_back() {
    for (rings, key) in [(true, "esc"), (false, "ctrl+u")] {
        let mut state = state(&[at("a", "1")]);
        (state.rings, state.view) = (rings, View::One(state.disks[0].id));
        let tree = tree::tree(&state);
        let back = tree
            .actions()
            .unwrap()
            .1
            .iter()
            .find(|a| a.id == "back")
            .unwrap();
        assert_eq!(back.shortcut, key);
    }
}

#[test]
fn numbers_are_written_as_on_a_disk() {
    let all = [
        (0, "0 B"),
        (999, "999 B"),
        (1_500, "1.5 KB"),
        (1_000_204_886_016, "1 TB"),
        (18_240_000_000_000, "18.2 TB"),
        (240_057_409_536, "240 GB"),
        (1_234_000_000_000_000_000, "1,234 PB"),
    ];
    for (bytes, is) in all {
        assert_eq!(words::size(bytes), is);
    }
    assert_eq!(words::size(u128::MAX).split(' ').next_back(), Some("PB"));
    assert_eq!(words::grouped(1_234_567), "1,234,567");
}

#[test]
fn all_of_it_is_in_english_too() {
    lang::with(lang::Lang::En, || {
        let bad = nvme("Old One", 500, |l| {
            (l[0], l[5]) = (4 | 1, 255);
            l[3] = 4;
            put(l, 160, 1);
        });
        let mut shown = Shown::new(|f| {
            f.add("Fast One", 'C', well("Fast One"));
            f.add("Old One", 'D', Says::Report(bad));
            f.add("Turning", 'E', Says::Report(hard_disk(8)));
            f.add("Ssd", 'F', Says::Report(sata_ssd()));
            f.add("Sleeper", 'G', Says::Lack(Lack::Asleep));
            let usb = report("Stick", Bus::Other(7), 64, Vec::new());
            f.add("Stick", 'H', Says::Report(usb));
        });
        let english = |shown: &Shown| {
            let all = format!("{:?}", shown.tree);
            assert!(!lang::has_chinese(&all), "{all}");
        };
        english(&shown);
        assert_eq!(
            shown.says("sum"),
            "6 disks · 1 to back up soon · 1 needs attention · 2 with no warnings · 2 with unknown status"
        );
        let titles: Vec<String> = shown.titles().iter().map(|t| t.to_string()).collect();
        for title in titles.iter().filter(|t| *t != "Stick") {
            shown.typed(title);
            shown.act("first");
            english(&shown);
            match title.as_str() {
                "Old One" => {
                    assert_eq!(shown.says("verdict"), "Back up soon");
                    assert_eq!(
                        [shown.says("finding1"), shown.says("finding2")],
                        [
                            "The disk’s available spare is down to 4%, below its limit of 10%.",
                            "Data couldn’t be read or written correctly 1 time so far.",
                        ]
                    );
                    assert_eq!(shown.fact("Critical warning"), "Yes (code 05h)");
                    assert_eq!(shown.fact("Power-on hours"), "8,632");
                }
                "ST4000DM004" => {
                    let found = shown.says("finding0");
                    assert_eq!(found, "8 sectors can’t be read reliably right now.");
                    assert_eq!(shown.fact("05 Reallocated Sectors Count"), "0");
                }
                "Sleeper" => {
                    shown.act("check");
                    english(&shown);
                    shown.act("no");
                }
                _ => assert_eq!(shown.says("verdict"), "No warnings"),
            }
            shown.act("copy");
            english(&shown);
            shown.act("back");
        }
        let copied = shown.fake.copied.lock().unwrap().join("\n");
        assert!(!lang::has_chinese(&copied), "{copied}");
        assert!(copied.starts_with("Disk Health: Fast One\r\nStatus: No warnings\r\n"));

        shown.typed("usb");
        assert_eq!(shown.titles(), ["Stick"]);
        shown.fake.unlisted.store(true, Ordering::Relaxed);
        shown.act("again");
        english(&shown);

        let whys = [
            Unknown::Virtual,
            Unknown::Bus(Bus::Other(8)),
            Unknown::NotAsked,
            Unknown::OnlyExpects,
            Unknown::Kind,
            Unknown::Maker,
        ]
        .map(Trouble::Unknown);
        let lacks = [
            Lack::SleepUnknown,
            Lack::Denied,
            Lack::NotProvided,
            Lack::Gone,
            Lack::Unreasonable,
            Lack::Other(5),
        ]
        .map(Trouble::Lack);
        for why in whys
            .into_iter()
            .chain(lacks)
            .chain([Trouble::Late, Trouble::Failed])
        {
            assert!(!lang::has_chinese(words::trouble(why)));
        }
    });
}

/// The list beside the disk is narrow: what is longer is cut.
#[test]
fn what_a_number_means_fits_beside_it_in_english() {
    lang::with(lang::Lang::En, || {
        let mut all = words::facts(&verdict(&nvme("Fast One", 1000, |_| ())));
        for standard in [true, false] {
            let mut of = verdict(&sata_ssd());
            let sata = of.sata.as_mut().unwrap();
            (sata.standard, sata.turns) = (standard, true);
            sata.reading.nand = Some(4000);
            sata.attributes
                .extend(verdict(&hard_disk(8)).sata.unwrap().attributes);
            of.limits.0 = Some(70);
            all.extend(words::facts(&of));
            all.extend(words::attributes(&of));
        }
        for name in ["Media errors", "Pending sectors", "NAND written"] {
            assert!(all.iter().any(|f| f.0 == name && !f.2.is_empty()), "{name}");
        }
        for (name, _, about) in all {
            assert!(about.chars().count() <= 28, "{name}: {about}");
        }
    });
}

/// They are two files of one version: a newer one is taken for both.
#[test]
fn the_attributes_have_english_names_where_they_have_chinese_ones() {
    // A line may be there twice, so how many there are does not tell.
    fn keys(names: &str) -> BTreeSet<(&str, u8)> {
        let mut section = "";
        let mut keys = BTreeSet::new();
        for line in names.lines() {
            match words::section(line) {
                Some(name) => section = name,
                None => {
                    let (id, name) = line.split_once('=').unwrap();
                    assert!(!name.trim().is_empty(), "{section} {line}");
                    let number = u8::from_str_radix(id, 16).unwrap();
                    // It is looked for as it is written.
                    assert_eq!(id, format!("{number:02X}"), "{section} {line}");
                    keys.insert((section, number));
                }
            }
        }
        keys
    }
    assert!(!lang::has_chinese(words::NAMES_EN));
    let chinese = include_str!("../../../../crates/cdi-rules/upstream/names.txt");
    let (chinese, english) = (keys(chinese), keys(words::NAMES_EN));
    assert!(chinese.len() > 100);
    let apart: Vec<_> = chinese.symmetric_difference(&english).collect();
    assert!(apart.is_empty(), "{apart:?}");
}

/// The pictures of the shop page: `tools/shots.ps1`.
#[test]
#[ignore = "takes pictures with FinalTools' gallery"]
fn store_shots() {
    let Some(mut shots) = ft_plugin_run::shots::Shots::of("disk-health") else {
        return;
    };
    let mut shoot = |shown: &Shown, name: &str| {
        let tree = shown.tree.clone();
        shots.take([(FromPlugin::Ui { tree }, Vec::new())]);
        shots.save(name, "");
    };
    let worn = nvme("WD Blue SN570 500GB", 500, |l| {
        l[5] = 104;
        put(l, 48, 610_000_000);
        put(l, 160, 2);
    });
    let mut shown = Shown::new(|f| {
        let good = nvme("Samsung SSD 990 PRO 2TB", 2000, |l| l[5] = 3);
        f.add("Samsung SSD 990 PRO 2TB", 'C', Says::Report(good));
        f.add("WD Blue SN570 500GB", 'D', Says::Report(worn));
        f.add("ST4000DM004", 'F', Says::Report(hard_disk(8)));
        f.add(
            "Portable SSD T7",
            'E',
            Says::Report(report("Portable SSD T7", Bus::Other(7), 1000, Vec::new())),
        );
    });
    shoot(&shown, "all");
    shown.press("Samsung SSD 990 PRO 2TB", "open");
    shoot(&shown, "well");
    shown.act("back");
    shown.press("WD Blue SN570 500GB", "open");
    shoot(&shown, "worn");
    shown.act("back");
    shown.press("ST4000DM004", "open");
    shoot(&shown, "sectors");
    let mut shown = Shown::new(|f| f.add("ST4000DM004", 'F', Says::Lack(Lack::Asleep)));
    shown.press("ST4000DM004", "check");
    shoot(&shown, "wake");
}
