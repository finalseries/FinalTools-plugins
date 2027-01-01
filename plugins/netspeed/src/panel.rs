//! The panel. Everything is in sight at once, in a window that is no higher than FinalTools' own can be, and as high in
//! every state: nothing moves while a test runs. It is one picture, and the dial in it is the button.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::Sender;
use std::sync::Arc;

use ft_plugin_guest::core::protocol::{FromPlugin, PictureId, RequestId};
use ft_plugin_guest::core::ui::{
    Event, Kind, ListRow, Node, Picture, RowButton, Spot, TextStyle, Tree,
};
use ft_plugin_guest::Remote;
use lang::{tr, trf, Text};

use crate::dial::{Seen, Shown};
use crate::kept::{Kept, Past};
use crate::line::{Line, Pill};
use crate::measure::{Fail, Report, Speed, Stage};
use crate::paint::{pills, HIGH, MIDDLE, OUTER, WIDE};
use crate::route::{Fail as NoRoute, Goal, Route};
use crate::server;

const COST: Text = Text::new("约 15 秒，几十 MB 到几 GB", "About 15 sec, up to a few GB");
const LOST: Text = Text::new(
    "关掉面板后，这些结果不会保留",
    "These results aren’t kept after you close the panel",
);
const NOT_FORGOTTEN: Text = Text::new(
    "没有清空成功，请再试一次",
    "Couldn’t clear the results. Try again",
);

/// The one picture: each that is sent takes the place of the one before.
const DIAL: PictureId = PictureId(1);

/// Set, it ends the test it was made for.
pub type Stop = Arc<AtomicBool>;

/// What a person wants that the panel does not do itself.
pub enum Wish {
    Test(Stop),
    Check(Stop, Goal),
    /// This text is to go to the clipboard.
    Copy(Copied, String),
}

/// What is copied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Copied {
    /// The result of this row.
    Row(usize),
    /// What is known of the line.
    Line,
}

/// What the panel is about when no test runs.
enum Rest {
    /// Nothing was begun: the last result, if there is one.
    Opened,
    Stopped,
    Done,
    /// What went wrong.
    Failed(Fail),
}

struct Forgets {
    save: RequestId,
    /// The results since, which are to stay.
    newer: usize,
}

pub struct Panel {
    remote: Remote,
    /// Whether FinalTools keeps records.
    keeps: bool,
    /// What is shown would not be there the next time.
    lost: bool,
    saves: u32,
    kept: Kept,
    /// The save that forgets what was kept until then. It is there until FinalTools has done it.
    forgets: Option<Forgets>,
    /// The last one failed.
    not_forgotten: bool,
    /// The test that runs.
    running: Option<Stop>,
    /// What it found so far, or the last one did.
    report: Report,
    rest: Rest,
    /// The row whose result was to be copied just now, and whether it was.
    copied: Option<(usize, bool)>,
    /// The results before are shown.
    past: bool,
    /// What is found of the line, which is shown in the place of the dial.
    line: Option<Line>,
    /// To what draws the pictures, which ends with the panel.
    dial: Sender<Seen>,
    /// The tests begun.
    tests: u32,
    closed: bool,
}

impl Panel {
    pub fn new(remote: Remote, keeps: bool, kept: Kept, dial: Sender<Seen>) -> Panel {
        Panel {
            dial,
            tests: 0,
            closed: false,
            remote,
            keeps,
            lost: !keeps,
            saves: 0,
            kept,
            forgets: None,
            not_forgotten: false,
            running: None,
            report: Report::default(),
            rest: Rest::Opened,
            copied: None,
            past: false,
            line: None,
        }
    }

    pub fn event(&mut self, event: Event) -> Option<Wish> {
        let line = self.line.as_ref();
        let id = match &event {
            Event::Clicked { id } | Event::SpotClicked { spot: id, .. } => id.as_str(),
            // An address is a line to check. A text after the keyword comes with the Enter that opened the panel: any
            // other begins nothing there.
            Event::Entered { text } if !text.is_empty() => {
                return match Goal::typed(text) {
                    _ if text.trim().is_empty() => None,
                    Some(goal) => self.check(goal),
                    None if line.is_some() && self.running.is_none() => {
                        self.leave();
                        self.line = Some(Line::wrong(text));
                        self.draw();
                        None
                    }
                    None => None,
                };
            }
            // Enter does what the filled button says.
            Event::Entered { .. } if self.past => "back",
            Event::Entered { .. } => match line {
                Some(line) if line.unfolded() => "shut",
                Some(line) if line.running().is_some() => "halt",
                Some(line) if line.is_wrong() => return None,
                Some(_) => "again",
                None => "go",
            },
            Event::RowButton { row, .. } => {
                let n = row.strip_prefix("past-")?.parse().ok()?;
                let past = self.kept.past.get(n);
                return past.map(|past| Wish::Copy(Copied::Row(n), copy(past)));
            }
            _ => return None,
        };
        self.copied = None;
        match id {
            "go" if self.line.is_some() => return None,
            "go" => return self.go().map(Wish::Test),
            "line" => return self.check(self.own()),
            "again" => {
                let goal = match &self.line.as_ref()?.goal {
                    Goal::Own(..) => self.own(),
                    typed => typed.clone(),
                };
                return self.check(goal);
            }
            "halt" => {
                let line = self.line.as_mut()?;
                line.running()?.store(true, Relaxed);
                line.ended(Err(NoRoute::Stopped), String::new());
            }
            "dial" => self.leave(),
            "hops" => self.line.as_mut()?.unfold(),
            "shut" => self.line.as_mut()?.fold(),
            "tell" => {
                let text = self.line.as_ref()?.copy()?;
                return Some(Wish::Copy(Copied::Line, text));
            }
            hop if hop.starts_with("hop-") => {
                let n = hop.strip_prefix("hop-")?.parse().ok()?;
                self.line.as_mut()?.choose(n);
            }
            "past" => self.past = true,
            "back" => {
                self.past = false;
                self.not_forgotten = false;
            }
            "forget" if self.forgets.is_some() => return None,
            "forget" if self.keeps => {
                self.not_forgotten = false;
                let save = self.send(&Kept::default());
                self.forgets = Some(Forgets { save, newer: 0 });
            }
            "forget" => {
                self.kept.past.clear();
                self.past = false;
            }
            _ => return None,
        }
        self.draw();
        None
    }

    /// This is on the clipboard, or not.
    pub fn copied(&mut self, what: Copied, copied: bool) {
        match (what, &mut self.line) {
            (Copied::Row(n), _) => self.copied = Some((n, copied)),
            (Copied::Line, Some(line)) => line.copied(copied),
            (Copied::Line, None) => {}
        }
        self.draw();
    }

    /// The way to the server of the test, by the address of the last one.
    fn own(&self) -> Goal {
        let host = server::servers().remove(0).host;
        Goal::Own(host, self.report.at)
    }

    /// Not while a test runs: the two would be in each other's way.
    fn check(&mut self, goal: Goal) -> Option<Wish> {
        if self.running.is_some() {
            return None;
        }
        self.leave();
        self.past = false;
        let (line, stop) = Line::begin(goal.clone());
        self.line = Some(line);
        self.draw();
        Some(Wish::Check(stop, goal))
    }

    /// Back to the dial. A check that runs ends.
    fn leave(&mut self) {
        if let Some(stop) = self.line.take().as_ref().and_then(Line::running) {
            stop.store(true, Relaxed);
        }
    }

    fn checks(&mut self, check: &Stop) -> Option<&mut Line> {
        let of = |line: &&mut Line| line.running().is_some_and(|r| Arc::ptr_eq(r, check));
        self.line.as_mut().filter(of)
    }

    /// `check` got this far.
    pub fn found(&mut self, check: &Stop, route: &Route) {
        if let Some(line) = self.checks(check) {
            line.told(route);
            // What can be pressed stays as it is.
            self.turn();
        }
    }

    /// `check` is over, at this time.
    pub fn checked(&mut self, check: &Stop, result: Result<Route, NoRoute>, at: String) {
        if let Some(line) = self.checks(check) {
            line.ended(result, at);
            self.draw();
        }
    }

    fn go(&mut self) -> Option<Stop> {
        let begun = if let Some(stop) = self.running.take() {
            stop.store(true, Relaxed);
            self.rest = Rest::Stopped;
            None
        } else {
            let stop = Stop::default();
            self.running = Some(stop.clone());
            self.report = Report::default();
            self.tests += 1;
            Some(stop)
        };
        self.draw();
        begun
    }

    /// Ends the test: nobody sees it any more.
    pub fn close(&mut self) {
        self.closed = true;
        self.leave();
        if let Some(stop) = self.running.take() {
            stop.store(true, Relaxed);
        }
    }

    fn runs(&self, test: &Stop) -> bool {
        self.running.as_ref().is_some_and(|r| Arc::ptr_eq(r, test))
    }

    /// `test` got this far. One that was stopped says nothing any more.
    pub fn told(&mut self, test: &Stop, report: &Report) {
        if self.runs(test) {
            self.report = report.clone();
            // The tree stays as it is: all of this is in the picture.
            self.turn();
        }
    }

    /// `test` is over, at this time.
    pub fn ended(&mut self, test: &Stop, result: Result<Report, Fail>, at: String) {
        if !self.runs(test) {
            return;
        }
        self.running = None;
        match result {
            Ok(report) => {
                self.rest = Rest::Done;
                if let Some(down) = report.down {
                    self.kept.add(Past {
                        at,
                        server: server(&report),
                        down: down.mbps,
                        up: report.up.map(|up| up.mbps),
                        latency: report.latency.map(|l| l.ms),
                        jitter: report.latency.map(|l| l.jitter),
                    });
                    match &mut self.forgets {
                        // It is saved once it is known which others stay: with them now, they would come back.
                        Some(forgets) => forgets.newer += 1,
                        None => self.save(),
                    }
                }
                self.report = report;
            }
            Err(fail) => {
                self.report = Report::default();
                self.rest = Rest::Failed(fail);
            }
        }
        self.draw();
    }

    fn save(&mut self) {
        if self.keeps {
            self.send(&self.kept.clone());
        }
    }

    fn send(&mut self, kept: &Kept) -> RequestId {
        self.saves += 1;
        let save = RequestId(self.saves);
        self.remote.save(save, &kept.write());
        save
    }

    /// Whether the record of this save arrived where FinalTools keeps it.
    pub fn saved(&mut self, save: RequestId, saved: bool) {
        if let Some(forgets) = self.forgets.take_if(|f| f.save == save) {
            if saved {
                self.kept.past.truncate(forgets.newer);
                self.past = false;
                self.lost = false;
            } else {
                // What is kept there is what it was.
                self.not_forgotten = true;
            }
            if forgets.newer > 0 {
                self.save();
            }
            self.draw();
        } else if self.lost == saved {
            self.lost = !saved;
            self.draw();
        }
    }

    pub fn draw(&self) {
        self.turn();
        self.remote.ui(self.tree());
    }

    /// What draws is told what to show. Its pictures come when they are drawn.
    pub fn turn(&self) {
        // Where Windows cannot draw, the results are still read in the list of them.
        let _ = self.dial.send(self.seen());
    }

    fn seen(&self) -> Seen {
        match &self.line {
            Some(line) => Seen::Line(line.card()),
            None => Seen::Dial(self.shown()),
        }
    }

    /// A picture of the dial. Whether more are wanted.
    pub fn picture(&self, png: &[u8]) -> bool {
        if !self.closed {
            self.remote
                .send(&FromPlugin::Picture { picture: DIAL }, png);
        }
        !self.closed
    }

    fn shown(&self) -> Shown {
        let none = Shown {
            test: self.tests,
            ..Shown::default()
        };
        let running = self.running.is_some();
        let report = &self.report;
        let loaded = |speed: Option<Speed>| speed.and_then(|s| s.loaded);
        let note = match (loaded(report.down), loaded(report.up)) {
            _ if running => String::new(),
            (Some(down), Some(up)) => trf!(
                "忙时 ↓ {}　↑ {}",
                "Busy: ↓ {}  ↑ {}",
                ms_text(down),
                ms_text(up)
            ),
            _ => COST.into(),
        };
        let later = report.later.map(wait);
        let (title, hint) = match &self.rest {
            _ if running => match report.stage {
                Stage::Down => (tr!("测下载", "Testing download"), String::new()),
                Stage::Up => (tr!("测上传", "Testing upload"), String::new()),
                Stage::Latency | Stage::Over => (tr!("测延迟", "Testing latency"), String::new()),
            },
            // The button says it all.
            Rest::Opened => ("", String::new()),
            Rest::Stopped => (
                tr!("已停止", "Stopped"),
                tr!("这次没有记下来", "This test wasn’t saved").into(),
            ),
            Rest::Done if report.up.is_none() => {
                let then =
                    later.unwrap_or_else(|| tr!("可以再测一次", "You can test again").into());
                (tr!("上传没有测到", "No upload result"), then)
            }
            Rest::Done => ("", String::new()),
            Rest::Failed(fail) => wrong(*fail),
        };
        let title = title.into();
        let none = Shown {
            can_check: !running,
            can_past: !running && !self.kept.past.is_empty(),
            note,
            ..none
        };
        if let (Rest::Opened, false, Some(past)) = (&self.rest, running, self.kept.past.first()) {
            // What it was is the first thing a person may want to know, and costs nothing.
            return Shown {
                before: true,
                title,
                hint,
                down: Some(past.down),
                up: past.up,
                latency: past.latency,
                jitter: past.jitter,
                server: called(&past.server),
                ..none
            };
        }
        let live = |stage| {
            let now = running && report.stage == stage && report.live > 0.0;
            now.then_some(report.live)
        };
        Shown {
            title,
            hint,
            down: report.down.map(|s| s.mbps).or(live(Stage::Down)),
            up: report.up.map(|s| s.mbps).or(live(Stage::Up)),
            runs: running.then_some((report.stage, report.part)),
            latency: report.latency.map(|l| l.ms),
            jitter: report.latency.map(|l| l.jitter),
            server: called(&server(report)),
            ..none
        }
    }

    /// What can be pressed in the picture: the buttons that are drawn, and the whole dial or each device.
    fn spots(&self) -> Vec<Spot> {
        let spot = |id: String, [x, y, width, height]: [f32; 4], round| Spot {
            id,
            x: x / WIDE,
            y: y / HIGH,
            width: width / WIDE,
            height: height / HIGH,
            round,
        };
        let button = |pill: &Pill| spot(pill.id.into(), pill.place, false);
        if let Some(line) = &self.line {
            let card = line.card();
            let devices = card.devices().into_iter().enumerate();
            let devices = devices.map(|(n, place)| spot(format!("hop-{n}"), place, false));
            return card.pills.iter().map(button).chain(devices).collect();
        }
        let around = 2.0 * OUTER;
        let dial = [MIDDLE.x - OUTER, MIDDLE.y - OUTER, around, around];
        let mut spots = vec![spot("go".into(), dial, true)];
        spots.extend(pills(&self.shown()).iter().map(button));
        spots
    }

    fn tree(&self) -> Tree {
        self.tree_of(self.past)
    }

    /// The results before, or the dial.
    fn tree_of(&self, past: bool) -> Tree {
        let button = |id: &str, label: &str, strong, enabled| {
            let label = label.into();
            let kind = Kind::Button {
                label,
                enabled,
                strong,
            };
            node(id, kind)
        };
        let children = if past {
            let rows = self.kept.past.iter().enumerate();
            let rows = rows.map(|(n, past)| before(n, past, self.copied));
            let rows = rows.collect();
            let hint = match self {
                _ if self.not_forgotten => NOT_FORGOTTEN.s(),
                _ if self.lost => LOST.s(),
                _ => "",
            };
            let below = vec![
                button("back", tr!("返回", "Back"), true, true),
                // It stretches between the two.
                text("space", hint, TextStyle::Hint),
                button(
                    "forget",
                    tr!("清空", "Clear"),
                    false,
                    self.forgets.is_none(),
                ),
            ];
            vec![
                node("past", Kind::List { rows }),
                node("below", Kind::Row { children: below }),
            ]
        } else {
            let dial = Kind::Picture {
                picture: Picture::Sent { picture: DIAL },
                caption: String::new(),
                large: true,
                spots: self.spots(),
            };
            vec![node("dial", dial)]
        };
        Tree {
            root: node("root", Kind::Column { children }),
        }
    }
}

/// What went wrong, and what can be done.
fn wrong(fail: Fail) -> (&'static str, String) {
    match fail {
        Fail::Later(seconds) => (tr!("测得太频繁了", "Too many tests"), wait(seconds)),
        Fail::Refused(status) => (
            tr!("服务器拒绝了测速", "Test refused"),
            trf!("请过一会儿再试（{status}）", "Try again later ({status})"),
        ),
        _ => (
            tr!("连不上测速服务器", "Can’t reach server"),
            tr!("按「检查线路」看看卡在哪", "Check Connection to see where").into(),
        ),
    }
}

/// What to do about [`Fail::Later`].
fn wait(seconds: u32) -> String {
    match seconds.div_ceil(60) {
        0 => tr!("请过一会儿再测", "Try again later").into(),
        minutes => trf!("{minutes} 分钟后才能再测", "Try again in {minutes} min"),
    }
}

/// For somebody else to read.
fn copy(past: &Past) -> String {
    let up = past
        .up
        .map(|up| trf!("，上传 {}", ", upload {}", mbps_text(up)));
    let latency = past
        .latency
        .map(|ms| trf!("，延迟 {}", ", latency {}", ms_text(ms)));
    trf!(
        "下载 {}{}{}（{}，{}）",
        "Download {}{}{} ({}, {})",
        mbps_text(past.down),
        up.unwrap_or_default(),
        latency.unwrap_or_default(),
        called(&past.server),
        at(&past.at)
    )
}

/// `Cloudflare TPE`, as it is kept: the server and its data centre.
fn server(report: &Report) -> String {
    match &report.place {
        Some(place) => format!("{} {place}", report.server),
        None => report.server.clone(),
    }
}

/// The same as it is shown: `Cloudflare 台北`, or the code of a city that has no name here. What was kept before has the
/// Chinese name of the city in the place of its code.
fn called(server: &str) -> String {
    let Some((name, place)) = server.split_once(' ') else {
        return server.into();
    };
    let city = server::city(place).or_else(|| server::kept_as(place));
    format!("{name} {}", city.map_or(place, |city| city.s()))
}

/// When a result was: it is kept as `12-24 17:30`.
pub fn at(kept: &str) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let english = || {
        let (date, clock) = kept.split_once(' ')?;
        let (month, day) = date.split_once('-')?;
        let month = MONTHS.get(month.parse::<usize>().ok()?.checked_sub(1)?)?;
        Some(format!("{month} {}, {clock}", day.parse::<u8>().ok()?))
    };
    match lang::current() {
        lang::Lang::Zh => None,
        lang::Lang::En => english(),
    }
    .unwrap_or_else(|| kept.into())
}

/// `↓ 244 Mbps　↑ 367 Mbps　延迟 5 ms`
fn results(past: &Past) -> String {
    let up = past.up.map_or("–".into(), mbps_text);
    let latency = past
        .latency
        .map(|ms| trf!("　延迟 {}", "  Latency {}", ms_text(ms)));
    let latency = latency.unwrap_or_default();
    trf!(
        "↓ {}　↑ {up}{latency}",
        "↓ {}  ↑ {up}{latency}",
        mbps_text(past.down)
    )
}

fn before(n: usize, past: &Past, copied: Option<(usize, bool)>) -> ListRow {
    let label = match copied {
        Some((row, true)) if row == n => tr!("已复制", "Copied"),
        Some((row, false)) if row == n => tr!("没有复制成功", "Couldn’t Copy"),
        _ => tr!("复制", "Copy"),
    };
    ListRow {
        id: format!("past-{n}"),
        icon: None,
        title: results(past),
        subtitle: called(&past.server),
        right: at(&past.at),
        buttons: vec![RowButton {
            id: "copy".into(),
            label: label.into(),
        }],
    }
}

/// A speed's number and its unit.
pub fn speed_digits(mbps: f64) -> (String, &'static str) {
    if mbps >= 999.5 {
        (digits(mbps / 1000.0), "Gbps")
    } else {
        (digits(mbps), "Mbps")
    }
}

fn mbps_text(mbps: f64) -> String {
    let (number, unit) = speed_digits(mbps);
    format!("{number} {unit}")
}

/// Whole milliseconds, or that it is less than one.
pub fn ms_text(ms: f64) -> String {
    match ms {
        ms if ms < 1.0 => "<1 ms".into(),
        ms => format!("{ms:.0} ms"),
    }
}

/// As many decimals as say something.
fn digits(n: f64) -> String {
    match n {
        n if n >= 99.95 => format!("{n:.0}"),
        n if n >= 9.995 => format!("{n:.1}"),
        n => format!("{n:.2}"),
    }
}

fn node(id: &str, kind: Kind) -> Node {
    let id = id.into();
    Node { id, kind }
}

fn text(id: &str, text: &str, style: TextStyle) -> Node {
    let text = text.into();
    node(id, Kind::Text { text, style })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::line::tests as line;
    use crate::measure::Latency;
    use crate::paint::measured;
    use ft_plugin_guest::{sent, Host};
    use std::sync::mpsc::channel;

    fn with(kept: Kept, keeps: bool) -> Panel {
        Panel::new(Host::default().remote(), keeps, kept, channel().0)
    }

    fn panel() -> Panel {
        with(Kept::default(), true)
    }

    fn act(panel: &mut Panel, id: &str) -> Option<Wish> {
        let tree = panel.tree();
        let spot: String = id.into();
        if tree.has_spot("dial", id) {
            let id = "dial".into();
            return panel.event(Event::SpotClicked { id, spot });
        }
        assert!(tree.find(id).is_some(), "{id} cannot be pressed");
        panel.event(Event::Clicked { id: spot })
    }

    /// What can be pressed in the picture.
    fn pressable(panel: &Panel) -> Vec<String> {
        let tree = panel.tree();
        assert_eq!(tree.check(), Ok(()));
        match tree.find("dial").map(|n| &n.kind) {
            Some(Kind::Picture { spots, .. }) => spots.iter().map(|s| s.id.clone()).collect(),
            _ => Vec::new(),
        }
    }

    /// Enter with nothing in the box, which is to begin a test.
    fn begin(panel: &mut Panel) -> Stop {
        let text = String::new();
        match panel.event(Event::Entered { text }) {
            Some(Wish::Test(test)) => test,
            _ => panic!("no test"),
        }
    }

    /// The labels of the buttons under the list, from left to right. None when the dial is shown.
    fn can(panel: &Panel) -> Vec<String> {
        let tree = panel.tree();
        assert_eq!(tree.check(), Ok(()));
        let Some(Kind::Row { children }) = tree.find("below").map(|n| &n.kind) else {
            return Vec::new();
        };
        let label = |n: &Node| match &n.kind {
            Kind::Button { label, .. } => Some(label.clone()),
            _ => None,
        };
        children.iter().filter_map(label).collect()
    }

    fn report() -> Report {
        let speed = |mbps, loaded| {
            let loaded = Some(loaded);
            Some(Speed { mbps, loaded })
        };
        Report {
            stage: Stage::Over,
            server: "Cloudflare".into(),
            place: Some("TPE".into()),
            latency: Some(Latency {
                ms: 5.02,
                jitter: 0.7,
            }),
            down: speed(271.3, 36.0),
            up: speed(1234.0, 120.4),
            at: None,
            later: None,
            live: 0.0,
            part: 1.0,
        }
    }

    fn past(at: &str) -> Past {
        Past {
            at: at.into(),
            server: "Cloudflare 高雄".into(),
            down: 244.0,
            up: Some(367.0),
            latency: Some(4.6),
            jitter: Some(0.4),
        }
    }

    /// What was to be saved: the number of each, and how many results it has.
    fn saves() -> Vec<(u32, usize)> {
        let save = |(message, record): &(FromPlugin, Vec<u8>)| match message {
            FromPlugin::Save { request } => Some((request.0, Kept::read(record).past.len())),
            _ => None,
        };
        sent().iter().filter_map(save).collect()
    }

    fn saved() -> usize {
        saves().len()
    }

    #[test]
    fn it_opens_with_what_is_known_and_begins_nothing() {
        let panel = panel();
        let shown = panel.shown();
        let known = [&shown.title, &shown.hint, &shown.note];
        assert_eq!(
            (known, shown.can_past),
            (["", "", COST.s()].map(String::from).each_ref(), false)
        );
        assert_eq!(shown.now(), None);
        let kept = Kept {
            past: vec![past("12-24 17:42")],
        };
        let mut panel = with(kept, true);
        let shown = Shown {
            before: true,
            can_check: true,
            can_past: true,
            note: COST.into(),
            down: Some(244.0),
            up: Some(367.0),
            latency: Some(4.6),
            jitter: Some(0.4),
            server: "Cloudflare 高雄".into(),
            ..Shown::default()
        };
        assert_eq!(panel.shown(), shown);
        // Text after the keyword begins nothing: a test costs something.
        let text = "x".into();
        assert!(panel.event(Event::Entered { text }).is_none());
        assert!(panel.running.is_none());
    }

    #[test]
    fn the_whole_dial_is_the_button_and_the_results_before_are_one_when_they_are_drawn() {
        let mut panel = panel();
        assert_eq!(pressable(&panel), ["go", "line"]);
        let Some(Wish::Test(test)) = act(&mut panel, "go") else {
            panic!("no test")
        };
        assert_eq!(pressable(&panel), ["go"]);
        panel.ended(&test, Ok(report()), "12-24 17:30".into());
        assert_eq!(pressable(&panel), ["go", "line", "past"]);
        // Not while a test runs: the picture does not have it then.
        begin(&mut panel);
        assert_eq!(pressable(&panel), ["go"]);
        let spots = panel.spots();
        let (go, wide, high) = (&spots[0], WIDE, HIGH);
        assert!(go.round && (go.width * wide - go.height * high).abs() < 0.01);
        assert!(((go.x + go.width / 2.0) * wide - MIDDLE.x).abs() < 0.01);
    }

    #[test]
    fn a_test_is_shown_as_it_goes_and_remembered() {
        let mut panel = panel();
        let test = begin(&mut panel);
        assert_eq!(panel.shown().title, "测延迟");
        let half = Report {
            stage: Stage::Down,
            down: None,
            up: None,
            live: 80.0,
            part: 0.4,
            ..report()
        };
        sent();
        panel.told(&test, &half);
        // The tree is not sent again for every number.
        assert!(sent().is_empty());
        let shown = Shown {
            title: "测下载".into(),
            down: Some(80.0),
            runs: Some((Stage::Down, 0.4)),
            latency: Some(5.02),
            jitter: Some(0.7),
            server: "Cloudflare 台北".into(),
            test: 1,
            ..Shown::default()
        };
        assert_eq!(panel.shown(), shown);
        assert_eq!(shown.now(), Some(80.0));
        let up = Report {
            stage: Stage::Up,
            down: report().down,
            live: 90.0,
            ..half
        };
        // Nothing has moved yet, or nothing does any more.
        let still = Report {
            live: 0.0,
            ..up.clone()
        };
        panel.told(&test, &still);
        assert_eq!(
            (panel.shown().title.as_str(), panel.shown().now()),
            ("测上传", None)
        );
        panel.told(&test, &up);
        assert_eq!(panel.shown().down, Some(271.3));
        assert_eq!(panel.shown().now(), Some(90.0));
        panel.ended(&test, Ok(report()), "12-24 17:30".into());
        assert_eq!(saved(), 1);
        let shown = panel.shown();
        assert_eq!((shown.title.as_str(), shown.runs), ("", None));
        assert_eq!((shown.down, shown.up), (Some(271.3), Some(1234.0)));
        assert_eq!(shown.note, "忙时 ↓ 36 ms　↑ 120 ms");
        assert!(panel.shown().can_past);
        assert!(!test.load(Relaxed));
    }

    #[test]
    fn the_results_before_are_a_list_and_can_be_forgotten() {
        let kept = Kept {
            past: vec![past("12-24 17:42"), past("12-23 09:00")],
        };
        let mut panel = with(kept, true);
        act(&mut panel, "past");
        assert_eq!(can(&panel), ["返回", "清空"]);
        match panel.tree().find("past").map(|n| &n.kind) {
            Some(Kind::List { rows }) => {
                assert_eq!(rows.len(), 2);
                assert_eq!(rows[0].title, "↓ 244 Mbps　↑ 367 Mbps　延迟 5 ms");
                assert_eq!(rows[1].right, "12-23 09:00");
            }
            other => panic!("{other:?}"),
        }
        // Enter goes back from here, and begins nothing.
        let text = String::new();
        assert!(panel.event(Event::Entered { text }).is_none());
        assert!(!panel.past);
        act(&mut panel, "past");
        saved();
        act(&mut panel, "forget");
        assert_eq!(saves(), [(1, 0)]);
        // They are there until FinalTools has done it, and it is asked once.
        assert!(panel.past && panel.shown().can_past);
        act(&mut panel, "forget");
        assert!(saves().is_empty());
        panel.saved(RequestId(1), true);
        assert!(!panel.past && !panel.shown().can_past);
        assert_eq!(panel.shown().down, None);
    }

    #[test]
    fn what_was_not_forgotten_is_still_there_and_it_says_so() {
        let kept = Kept {
            past: vec![past("12-24 17:42")],
        };
        let mut panel = with(kept, true);
        act(&mut panel, "past");
        act(&mut panel, "forget");
        panel.saved(RequestId(1), false);
        assert!(panel.past && panel.kept.past.len() == 1);
        assert_eq!(said(&panel), NOT_FORGOTTEN);
        // Once more, and it is.
        saves();
        act(&mut panel, "forget");
        assert_eq!((said(&panel).as_str(), saves()), ("", vec![(2, 0)]));
        panel.saved(RequestId(2), true);
        assert!(!panel.past && panel.kept.past.is_empty());
    }

    #[test]
    fn a_result_since_is_not_forgotten() {
        for done in [true, false] {
            let kept = Kept {
                past: vec![past("12-24 17:42"), past("12-23 09:00")],
            };
            let mut panel = with(kept, true);
            act(&mut panel, "past");
            act(&mut panel, "forget");
            act(&mut panel, "back");
            let test = begin(&mut panel);
            panel.ended(&test, Ok(report()), "12-24 18:00".into());
            // Not with those that are to be forgotten.
            assert_eq!(saves(), [(1, 0)]);
            panel.saved(RequestId(1), done);
            assert_eq!(panel.kept.past[0].at, "12-24 18:00");
            // What is kept in the end is what is shown.
            let left = if done { 1 } else { 3 };
            assert_eq!((panel.kept.past.len(), saves()), (left, vec![(2, left)]));
        }
    }

    #[test]
    fn without_records_they_are_forgotten_at_once() {
        let kept = Kept {
            past: vec![past("12-24 17:42")],
        };
        let mut panel = with(kept, false);
        act(&mut panel, "past");
        act(&mut panel, "forget");
        assert!(saves().is_empty() && !panel.past && panel.kept.past.is_empty());
    }

    #[test]
    fn a_result_is_copied_as_a_sentence() {
        let kept = Kept {
            past: vec![past("12-24 18:00"), past("12-24 17:42")],
        };
        let mut panel = with(kept, true);
        act(&mut panel, "past");
        let press = |panel: &mut Panel, row: &str| {
            let (list, row, button) = ("past".into(), row.into(), "copy".into());
            panel.event(Event::RowButton { list, row, button })
        };
        let Some(Wish::Copy(Copied::Row(1), text)) = press(&mut panel, "past-1") else {
            panic!("nothing to copy")
        };
        assert_eq!(
            text,
            "下载 244 Mbps，上传 367 Mbps，延迟 5 ms（Cloudflare 高雄，12-24 17:42）"
        );
        assert!(press(&mut panel, "past-2").is_none());
        let labels = |panel: &Panel| match panel.tree().find("past").map(|n| &n.kind) {
            Some(Kind::List { rows }) => rows.iter().map(|r| r.buttons[0].label.clone()).collect(),
            _ => Vec::new(),
        };
        assert_eq!(labels(&panel), ["复制", "复制"]);
        panel.copied(Copied::Row(1), true);
        assert_eq!(labels(&panel), ["复制", "已复制"]);
        panel.copied(Copied::Row(0), false);
        assert_eq!(labels(&panel), ["没有复制成功", "复制"]);
        act(&mut panel, "back");
        act(&mut panel, "past");
        assert_eq!(labels(&panel), ["复制", "复制"]);
    }

    #[test]
    fn a_stopped_test_says_nothing_any_more() {
        let mut panel = panel();
        let first = begin(&mut panel);
        assert!(act(&mut panel, "go").is_none());
        assert!(first.load(Relaxed));
        assert_eq!(panel.shown().title, "已停止");
        let second = begin(&mut panel);
        panel.told(&first, &report());
        panel.ended(&first, Ok(report()), String::new());
        assert_eq!(panel.shown().title, "测延迟");
        assert!(panel.kept.past.is_empty());
        panel.close();
        assert!(second.load(Relaxed));
    }

    fn enter(panel: &mut Panel, text: &str) -> Option<Wish> {
        let text = text.into();
        panel.event(Event::Entered { text })
    }

    fn checks(wish: Option<Wish>) -> (Stop, Goal) {
        match wish {
            Some(Wish::Check(stop, goal)) => (stop, goal),
            _ => panic!("no check"),
        }
    }

    #[test]
    fn the_line_is_checked_and_unfolded_and_left() {
        let mut panel = panel();
        let (check, goal) = checks(act(&mut panel, "line"));
        assert_eq!(goal, Goal::Own("speed.cloudflare.com".into(), None));
        assert_eq!(pressable(&panel), ["halt", "dial"]);
        sent();
        let route = line::usual([0; 6]);
        panel.found(&check, &route);
        // The tree is not sent again for every round.
        assert!(sent().is_empty());
        panel.checked(&check, Ok(route), "01-01 15:20".into());
        assert_eq!(pressable(&panel), ["hops", "again", "dial"]);
        act(&mut panel, "hops");
        let hops = (0..6).map(|n| format!("hop-{n}"));
        let wanted: Vec<String> = ["tell", "shut"]
            .map(String::from)
            .into_iter()
            .chain(hops)
            .collect();
        assert_eq!(pressable(&panel), wanted);
        act(&mut panel, "hop-1");
        let title = |panel: &Panel| panel.line.as_ref().map(|line| line.card().title);
        assert_eq!(title(&panel).as_deref(), Some("运营商"));
        let Some(Wish::Copy(Copied::Line, text)) = act(&mut panel, "tell") else {
            panic!("nothing to copy")
        };
        assert!(text.contains("203.0.113.1") && text.contains("01-01 15:20"));
        panel.copied(Copied::Line, true);
        let labels = panel.line.as_ref().unwrap().card().pills;
        assert_eq!(labels[0].label, "已复制");
        // Enter does what the filled button says: back, and then once more.
        assert!(enter(&mut panel, "").is_none());
        let (again, _) = checks(enter(&mut panel, ""));
        assert!(enter(&mut panel, "").is_none());
        assert!(again.load(Relaxed));
        assert_eq!(title(&panel).as_deref(), Some("已停止"));
        act(&mut panel, "dial");
        assert_eq!(pressable(&panel), ["go", "line"]);
        // None of it is kept.
        assert!(saves().is_empty());
    }

    #[test]
    fn a_typed_address_is_checked_and_nothing_else_is() {
        let mut panel = panel();
        for text in [" ", "x", "300", "a b"] {
            assert!(enter(&mut panel, text).is_none() && panel.line.is_none());
        }
        let (first, goal) = checks(enter(&mut panel, "https://github.com/x"));
        assert_eq!(goal, Goal::Host("github.com".into()));
        // The next one takes its place, and the first has nothing to say any more.
        let (second, _) = checks(enter(&mut panel, "1.1.1.1"));
        assert!(first.load(Relaxed) && !second.load(Relaxed));
        panel.checked(&first, Ok(line::usual([0; 6])), String::new());
        assert!(panel.line.as_ref().unwrap().running().is_some());
        panel.checked(&second, Err(NoRoute::Proxy), String::new());
        // The same once more.
        assert_eq!(
            checks(act(&mut panel, "again")).1,
            Goal::Host("1.1.1.1".into())
        );
        assert!(enter(&mut panel, "what").is_none());
        assert_eq!(pressable(&panel), ["dial"]);
        assert!(enter(&mut panel, "").is_none());
        let (last, _) = checks(enter(&mut panel, "1.1.1.1"));
        panel.close();
        assert!(last.load(Relaxed));
    }

    #[test]
    fn a_test_and_a_check_are_never_at_once() {
        let mut panel = panel();
        let test = begin(&mut panel);
        assert!(enter(&mut panel, "github.com").is_none());
        let id = "line".into();
        assert!(panel.event(Event::Clicked { id }).is_none());
        assert!(panel.line.is_none() && !test.load(Relaxed));
        let at = "192.0.2.80".parse().ok();
        let report = Report { at, ..report() };
        panel.ended(&test, Ok(report), String::new());
        // To the same one that the test was with.
        let (check, goal) = checks(act(&mut panel, "line"));
        assert_eq!(goal, Goal::Own("speed.cloudflare.com".into(), at));
        // Not from a card, where it is not drawn.
        let id = "go".into();
        assert!(panel.event(Event::Clicked { id }).is_none());
        assert!(panel.running.is_none() && !check.load(Relaxed));
    }

    #[test]
    fn what_went_wrong_is_said() {
        let mut panel = panel();
        let mut after = |result| {
            let test = begin(&mut panel);
            panel.ended(&test, result, "12-24 17:30".into());
            let Shown { title, hint, .. } = panel.shown();
            (title, hint)
        };
        let wrong = |what: &str, then: &str| (what.to_string(), then.to_string());
        assert_eq!(
            after(Err(Fail::Refused(403))),
            wrong("服务器拒绝了测速", "请过一会儿再试（403）")
        );
        assert_eq!(
            after(Err(Fail::Later(3403))),
            wrong("测得太频繁了", "57 分钟后才能再测")
        );
        assert_eq!(
            after(Err(Fail::Unreachable)),
            wrong("连不上测速服务器", "按「检查线路」看看卡在哪")
        );
        // The speed down is worth remembering without the one up.
        let one = Report {
            up: None,
            ..report()
        };
        assert_eq!(after(Ok(one)), wrong("上传没有测到", "可以再测一次"));
        // Not before the time that the server told.
        let limited = Report {
            up: None,
            later: Some(3403),
            ..report()
        };
        assert_eq!(
            after(Ok(limited)),
            wrong("上传没有测到", "57 分钟后才能再测")
        );
        assert_eq!(wait(0), "请过一会儿再测");
        assert_eq!(panel.kept.past.len(), 2);
    }

    /// Under the results before.
    fn said(panel: &Panel) -> String {
        let tree = Panel::tree_of(panel, true);
        match tree.find("space").map(|n| &n.kind) {
            Some(Kind::Text { text, .. }) => text.clone(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_host_that_keeps_no_records_is_sent_none() {
        let mut panel = with(Kept::default(), false);
        let test = begin(&mut panel);
        panel.ended(&test, Ok(report()), String::new());
        assert_eq!(saved(), 0);
        // It says so.
        assert_eq!(said(&panel), LOST);
        let mut panel = self::panel();
        assert_eq!(said(&panel), "");
        panel.saved(RequestId(1), false);
        assert_eq!(said(&panel), LOST);
        panel.saved(RequestId(2), true);
        assert_eq!(said(&panel), "");
    }

    #[test]
    fn numbers_have_the_decimals_that_say_something() {
        let texts = [0.0, 2.714, 9.996, 27.14, 99.96, 271.4, 999.4].map(mbps_text);
        let wanted = ["0.00", "2.71", "10.0", "27.1", "100", "271", "999"];
        assert_eq!(texts, wanted.map(|n| format!("{n} Mbps")));
        assert_eq!(mbps_text(999.6), "1.00 Gbps");
        let texts = [0.3, 4.6, 36.0, 120.4].map(ms_text);
        assert_eq!(texts, ["<1 ms", "5 ms", "36 ms", "120 ms"]);
    }

    #[test]
    fn what_is_kept_is_shown_in_the_language_in_use() {
        let kept = |at: &str, server: &str| Past {
            server: server.into(),
            ..past(at)
        };
        let old = kept("12-24 17:42", "Cloudflare 高雄");
        let new = kept("01-03 09:05", "Cloudflare KHH");
        let other = kept("", "Cloudflare TST");
        let all = || [&old, &new, &other].map(|p| [called(&p.server), at(&p.at)]);
        let city = "Cloudflare 高雄";
        assert_eq!(
            all(),
            [
                [city, "12-24 17:42"],
                [city, "01-03 09:05"],
                ["Cloudflare TST", ""]
            ]
        );
        let city = "Cloudflare Kaohsiung";
        assert_eq!(
            lang::with(lang::Lang::En, all),
            [
                [city, "Dec 24, 17:42"],
                [city, "Jan 3, 09:05"],
                ["Cloudflare TST", ""]
            ]
        );
        // What is kept does not depend on it.
        assert_eq!(
            lang::with(lang::Lang::En, || server(&report())),
            "Cloudflare TPE"
        );
    }

    #[test]
    fn all_of_it_is_in_english_too() {
        lang::with(lang::Lang::En, || {
            let kept = Kept {
                past: vec![past("12-24 17:42")],
            };
            let mut panel = with(kept, false);
            let seen = |panel: &Panel| {
                let all = [false, true].map(|past| panel.tree_of(past));
                let all = format!("{:?} {all:?}", panel.shown());
                assert!(!lang::has_chinese(&all), "{all}");
                panel.shown()
            };
            assert_eq!(seen(&panel).server, "Cloudflare Kaohsiung");
            assert_eq!(said(&panel), LOST.both()[1]);
            for stage in [Stage::Latency, Stage::Down, Stage::Up] {
                let test = begin(&mut panel);
                let report = Report { stage, ..report() };
                panel.told(&test, &report);
                assert!(seen(&panel).title.starts_with("Testing "));
                // And stops.
                act(&mut panel, "go");
                assert_eq!(seen(&panel).title, "Stopped");
            }
            let mut after = |result| {
                let test = begin(&mut panel);
                panel.ended(&test, result, "12-24 17:30".into());
                seen(&panel)
            };
            let Shown { title, hint, .. } = after(Err(Fail::Later(3403)));
            assert_eq!([title, hint], ["Too many tests", "Try again in 57 min"]);
            after(Err(Fail::Refused(403)));
            let Shown { title, hint, .. } = after(Err(Fail::Unreachable));
            let wanted = ["Can’t reach server", "Check Connection to see where"];
            assert_eq!([title, hint], wanted);
            let one = Report {
                up: None,
                ..report()
            };
            after(Ok(one));
            // Neither the buttons nor what is said under the dial run into it.
            let shown = after(Err(Fail::Unreachable));
            let [check, before] = &pills(&shown)[..] else {
                panic!("no buttons")
            };
            for pill in [check, before] {
                let room = pill.place[2] - measured(pill.label, 12.0, false);
                assert!(room > 14.0, "{pill:?}: {room}");
            }
            let [left, top, _, high] = check.place;
            let (end, middle) = (left + high / 2.0, top + high / 2.0);
            let far = (end - MIDDLE.x).hypot(middle - MIDDLE.y) - high / 2.0;
            assert!(far > OUTER + 4.0, "{far}");
            let half = measured(&shown.hint, 12.0, false) / 2.0;
            assert!(half.hypot(116.0) < OUTER, "{half}");
            assert_eq!(after(Ok(report())).note, "Busy: ↓ 36 ms  ↑ 120 ms");
            assert_eq!(
                copy(&past("12-24 17:42")),
                "Download 244 Mbps, upload 367 Mbps, latency 5 ms (Cloudflare Kaohsiung, Dec 24, 17:42)"
            );
        });
    }

    #[test]
    fn another_language_loses_nothing_of_a_check() {
        let english = |panel: &Panel| {
            lang::with(lang::Lang::En, || {
                sent();
                panel.draw();
                let all = format!("{:?} {:?}", panel.seen(), sent());
                assert!(!lang::has_chinese(&all), "{all}");
                pressable(panel)
            })
        };
        let mut panel = panel();
        let (check, _) = checks(act(&mut panel, "line"));
        assert_eq!(english(&panel), pressable(&panel));
        assert!(!check.load(Relaxed));
        panel.checked(&check, Ok(line::usual([0; 6])), "01-01 15:20".into());
        act(&mut panel, "hops");
        act(&mut panel, "hop-1");
        let before = panel.seen();
        assert_eq!(english(&panel), pressable(&panel));
        assert_eq!(panel.seen(), before);
        // It is copied in the language of the time.
        let copied = lang::with(lang::Lang::En, || act(&mut panel, "tell"));
        let Some(Wish::Copy(Copied::Line, text)) = copied else {
            panic!("nothing to copy")
        };
        assert!(text.contains("Jan 1, 15:20") && !lang::has_chinese(&text));
    }

    #[test]
    fn a_closed_panel_wants_no_more_pictures() {
        let mut panel = panel();
        sent();
        assert!(panel.picture(b"png") && sent().len() == 1);
        panel.close();
        assert!(!panel.picture(b"png") && sent().is_empty());
    }

    /// The panel as it is now, with its picture. The needle stands where it is to be.
    fn seen(panel: &Panel) -> Vec<(FromPlugin, Vec<u8>)> {
        sent();
        let (dial, shown) = channel();
        dial.send(panel.seen()).unwrap();
        let first = |png: &[u8]| {
            panel.picture(png);
            false
        };
        crate::dial::work(&shown, first).unwrap();
        panel.draw();
        sent()
    }

    /// For the store (`tools/shots.ps1`): made-up results.
    #[test]
    #[ignore = "writes the panels of the store's pictures: tools/shots.ps1"]
    fn store_shots() {
        let Some(mut shots) = ft_plugin_run::shots::Shots::of("netspeed") else {
            return;
        };
        let before = |at: &str, down, up, ms| Past {
            down,
            up: Some(up),
            latency: Some(ms),
            server: lang::tr!("Cloudflare 香港", "Cloudflare Hong Kong").into(),
            ..past(at)
        };
        let kept = Kept {
            past: vec![
                before("12-23 21:06", 268.0, 351.0, 5.0),
                before("12-21 08:40", 254.0, 348.0, 4.0),
                before("12-18 22:15", 96.4, 187.0, 11.0),
            ],
        };
        let mut panel = with(kept, true);
        let test = begin(&mut panel);
        let half = Report {
            stage: Stage::Down,
            down: None,
            up: None,
            place: Some("HKG".into()),
            live: 286.0,
            part: 0.6,
            ..report()
        };
        panel.told(&test, &half);
        shots.take(seen(&panel));
        shots.save("running", "");
        let speed = |mbps, loaded| {
            let loaded = Some(loaded);
            Some(Speed { mbps, loaded })
        };
        let done = Report {
            down: speed(293.0, 24.0),
            up: speed(364.0, 38.0),
            place: Some("HKG".into()),
            ..report()
        };
        panel.ended(&test, Ok(done), "12-24 19:30".into());
        shots.take(seen(&panel));
        shots.save("done", "");
        act(&mut panel, "past");
        shots.take(seen(&panel));
        shots.save("past", "");
        act(&mut panel, "back");
        // With each of these: what it looks like, folded and not.
        let mut show = |lost, folded: &str, unfolded: &str| {
            let (check, _) = checks(act(&mut panel, "line"));
            panel.checked(&check, Ok(line::usual(lost)), String::new());
            shots.take(seen(&panel));
            shots.save(folded, "");
            act(&mut panel, "hops");
            shots.take(seen(&panel));
            shots.save(unfolded, "");
            act(&mut panel, "shut");
            act(&mut panel, "dial");
        };
        show([0; 6], "line", "hops");
        show([0, 4, 4, 0, 4, 4], "broken", "broken-hops");
    }
}
