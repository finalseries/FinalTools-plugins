//! 运行状态 (04-preferences' REQ-461 to REQ-466, SAFE-416): whether what the program and its plug-ins use is as it should be, and
//! the 异常记录 that is kept where it is not.
//!
//! A record holds numbers, kinds and a few names, never a text from anywhere else: there is no field for one. How it reads is
//! made when somebody looks ([`Record::text`]), so that it says how long ago things were then.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::crash::known;
use crate::{tr, trf};

pub const MB: u64 = 1 << 20;
/// The limit of a plug-in whose author gave none, in MB (REQ-462 ②).
pub const COMMON: u32 = 10;
/// How long one rests before it is judged, and the shortest time its share of the processor is taken over (REQ-462 ③).
pub const RESTS: Duration = Duration::from_secs(60);
/// How long what went wrong is told after it runs again (REQ-462 ⑥), in seconds.
pub const TOLD: u64 = 10 * 60;
/// The most records kept, and for how long in seconds (REQ-464 ④).
pub const KEPT: usize = 20;
pub const KEPT_SECS: u64 = 30 * 24 * 60 * 60;
/// The most steps a record holds (REQ-464 ②).
pub const STEPS: usize = 50;
/// So many are held, each for itself: what is heard of late, or comes from another course, may have been between any two.
const HELD: usize = 8 * STEPS;
/// What is left after something was done is more than this, or it is none.
const LEFT: u64 = MB / 2;
/// So often what one has for itself rose before it is 一直在涨, and so often it did not before it is none any more (REQ-462 ⑦).
const RISES: u32 = 5;
/// The most processes a record lists.
const PROCESSES: usize = 20;
/// Of so many plug-ins at most it is kept what they had at rest.
const PLUGINS: usize = 1000;

/// How something is, the more serious the greater.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    /// 不判断
    #[default]
    Unjudged,
    /// 正常
    Well,
    /// 偏高
    High,
    /// 不健康
    Unwell,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            State::Unjudged => tr!("不判断", "Not judged"),
            State::Well => tr!("正常", "Normal"),
            State::High => tr!("偏高", "High"),
            State::Unwell => tr!("不健康", "Unhealthy"),
        }
    }
}

/// What one has for itself, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Has {
    /// 申请的内存: all of it, in memory or not.
    pub claimed: u64,
    /// 实际占用: what of it is in memory.
    pub used: u64,
}

impl std::ops::Add for Has {
    type Output = Has;

    fn add(self, other: Has) -> Has {
        Has { claimed: self.claimed + other.claimed, used: self.used + other.used }
    }
}

/// What `used` bytes in memory are where `limit` is the most there should be.
pub fn of_memory(used: u64, limit: u64) -> State {
    match used {
        u if u <= limit => State::Well,
        u if u <= limit.saturating_mul(2) => State::High,
        _ => State::Unwell,
    }
}

/// The share of one processor that `spent` in `over` is, in thousandths, and what that is for one that rests.
pub fn of_processor(spent: Duration, over: Duration) -> (State, u32) {
    let (spent, over) = (spent.as_nanos(), over.as_nanos().max(1));
    // What is shown is rounded down; what is just past a border is past it.
    let state = match spent {
        s if s * 10 <= over => State::Well,
        s if s * 2 <= over => State::High,
        _ => State::Unwell,
    };
    (state, (spent * 1000 / over).min(u32::MAX.into()) as u32)
}

/// How 申请的内存 goes from one rest to the next, for one process: whether it is 一直在涨 (REQ-462 ⑦).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Climb {
    /// When it was read last.
    at: Option<Instant>,
    from: u64,
    /// What it is counted from: what is not [`LEFT`] more or less is the same.
    last: u64,
    rises: u32,
    /// How often in a row it did not rise.
    still: u32,
}

/// So it rose: from this to that, in so many steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Climbed {
    pub from: u64,
    pub to: u64,
    pub times: u32,
}

impl Climb {
    /// It has `claimed` `now`, when that says something. What is read again within a minute says nothing new.
    pub fn read(&mut self, claimed: u64, now: Instant) {
        let first = match self.at {
            Some(at) if now.saturating_duration_since(at) < RESTS => return,
            at => at.is_none(),
        };
        self.at = Some(now);
        if first || claimed.saturating_add(LEFT) < self.last {
            self.again(claimed);
        } else if claimed > self.last.saturating_add(LEFT) {
            (self.last, self.rises, self.still) = (claimed, self.rises.saturating_add(1), 0);
        } else {
            self.still += 1;
            if self.still >= RISES {
                self.again(self.last);
            }
        }
    }

    fn again(&mut self, from: u64) {
        (self.from, self.last, self.rises, self.still) = (from, from, 0, 0);
    }

    /// How it rose, where that is more than it may for one that has `limit`.
    pub fn is_over(&self, limit: u64) -> Option<Climbed> {
        (self.rises >= RISES && self.last - self.from > limit).then_some(Climbed { from: self.from, to: self.last, times: self.rises })
    }
}

/// One that has nothing to do, since a moment.
#[derive(Clone, Copy, Debug)]
pub struct Rest {
    since: Instant,
    /// When its share of the processor was taken last, and the time it had had then.
    from: (Instant, Duration),
    share: Option<(State, u32, Duration)>,
}

/// What one that rests comes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Judged {
    pub has: Has,
    pub memory: State,
    /// What it has for itself is 一直在涨.
    pub climbed: Option<Climbed>,
    /// With the share of one processor, in thousandths.
    pub processor: (State, u32),
    /// What that is the average over.
    pub over: Duration,
}

impl Judged {
    pub fn state(&self) -> State {
        self.memory.max(self.processor.0).max(if self.climbed.is_some() { State::High } else { State::Unjudged })
    }
}

impl Rest {
    /// It rests from `now` on, having had so much of the processor.
    pub fn new(now: Instant, cpu: Duration) -> Rest {
        Rest { since: now, from: (now, cpu), share: None }
    }

    /// Whether it rests long enough to be judged.
    pub fn is_long(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.since) >= RESTS
    }

    /// Judges it by what it has now, if it rests long enough. Its share of the processor is the one since it was taken last, and
    /// stays as it was while that is not long enough ago. How its memory goes from one rest to the next is not its to say ([`Climb`]).
    pub fn judge(&mut self, now: Instant, has: Has, cpu: Duration, limit: u64) -> Option<Judged> {
        if !self.is_long(now) {
            return None;
        }
        let over = now.saturating_duration_since(self.from.0);
        if over >= RESTS {
            let (state, share) = of_processor(cpu.saturating_sub(self.from.1), over);
            self.share = Some((state, share, over));
            self.from = (now, cpu);
        }
        let (state, share, over) = self.share?;
        Some(Judged { has, memory: of_memory(has.used, limit), climbed: None, processor: (state, share), over })
    }
}

/// Whose record it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    Main,
    Screenshot,
    Files,
    /// By its id.
    Plugin(String),
}

/// A name in both languages.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Name {
    pub zh: String,
    pub en: String,
}

impl Name {
    pub fn here(&self) -> &str {
        match crate::lang::current() {
            crate::lang::Lang::Zh => &self.zh,
            crate::lang::Lang::En => &self.en,
        }
    }
}

/// The kinds of things a plug-in has to do (REQ-464 ②).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Job {
    Starting,
    Opening,
    Closing,
    /// What was typed.
    Input,
    /// What was pressed or set in its panel.
    Press,
    /// Files dropped on it.
    Drop,
    /// What it asked for came: a file, an answer from the network.
    Reply,
    /// A question of the input window.
    Answer,
    Preview,
    Settings,
    /// Something it was told of, such as another theme.
    News,
}

impl Job {
    pub fn name(self) -> &'static str {
        match self {
            Job::Starting => tr!("启动", "starting"),
            Job::Opening => tr!("打开", "opening"),
            Job::Closing => tr!("关闭面板", "closing its panel"),
            Job::Input => tr!("输入的内容", "what was typed"),
            Job::Press => tr!("面板里的操作", "an action in its panel"),
            Job::Drop => tr!("拖进来的文件", "dropped files"),
            Job::Reply => tr!("读到的文件或网络的答复", "a file or an answer from the network"),
            Job::Answer => tr!("输入窗的提问", "a question from the launcher"),
            Job::Preview => tr!("文件预览", "a file preview"),
            Job::Settings => tr!("它的设置", "its settings"),
            Job::News => tr!("本程序的通知", "a notice from FinalTools"),
        }
    }
}

/// How the file search stands, as a step says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Search {
    Building,
    CatchingUp,
    Current,
    /// It runs, and can't use the folder for its index.
    NoFolder,
    Stopped,
}

/// What was done (REQ-464 ②).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Did {
    Started,
    Ended,
    Quit,
    Updated,
    PanelOpened,
    PanelClosed,
    WindowOpened,
    WindowClosed,
    /// So many of them one after the other, and how long the longest took.
    Done { job: Job, times: u32, ms: u64 },
    Summoned,
    CentreOpened,
    CentreLeft,
    Woke,
    Files(Search),
}

impl Did {
    fn says(self) -> String {
        match self {
            Did::Started => tr!("启动", "Started").into(),
            Did::Ended => tr!("结束", "Ended").into(),
            Did::Quit => tr!("意外退出", "Quit unexpectedly").into(),
            Did::Updated => tr!("更新", "Updated").into(),
            Did::PanelOpened => tr!("打开面板", "Opened its panel").into(),
            Did::PanelClosed => tr!("关闭面板", "Closed its panel").into(),
            Did::WindowOpened => tr!("打开窗口", "Opened its window").into(),
            Did::WindowClosed => tr!("关闭窗口", "Closed its window").into(),
            Did::Done { job, times: ..=1, ms } => trf!("处理完{}，用了 {}", "Done with {} in {}", job.name(), span(ms)),
            Did::Done { job, times, ms } => trf!("处理完{} {times} 次，最长 {}", "Done with {} {times} times, {} at the longest", job.name(), span(ms)),
            Did::Summoned => tr!("呼出输入窗", "Launcher opened").into(),
            Did::CentreOpened => tr!("打开设置中心", "Settings opened").into(),
            Did::CentreLeft => tr!("离开设置中心", "Settings closed").into(),
            Did::Woke => tr!("电脑从睡眠恢复", "Computer woke from sleep").into(),
            Did::Files(Search::Building) => tr!("文件搜索：正在建立索引", "File search: building the index").into(),
            Did::Files(Search::CatchingUp) => tr!("文件搜索：正在补上变动", "File search: catching up").into(),
            Did::Files(Search::Current) => tr!("文件搜索：已是最新", "File search: up to date").into(),
            Did::Files(Search::NoFolder) => tr!("文件搜索：存放索引的文件夹不能使用", "File search: the folder for its index can’t be used").into(),
            Did::Files(Search::Stopped) => tr!("文件搜索：停止", "File search: stopped").into(),
        }
    }
}

/// Who did it, in a record about somebody else.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Who {
    /// A plug-in of the store's.
    Listed(Name),
    /// Any other: it is not named (REQ-465 ③).
    Other,
}

/// When a thing happened as long as the program runs, which puts things of one second in their order. It is in no file, and makes no
/// two steps different.
#[derive(Clone, Copy, Debug, Default)]
pub struct Moment(Option<Instant>, Turn);

/// What was before a moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Turn {
    /// How often something happened around the plug-ins ([`Moment::around`]).
    around: u64,
    /// The last [`Moment::border`].
    border: Option<Instant>,
}

/// With the last moment there was.
static TURN: Mutex<(Turn, Option<Instant>)> = Mutex::new((Turn { around: 0, border: None }, None));

impl Moment {
    /// Now, after `turns`. No two are the same, also where the clock did not go on between them: each is later than those before it.
    fn after(turns: impl FnOnce(&mut Turn, Instant)) -> (Instant, Moment) {
        let mut all = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        let (turn, last) = &mut *all;
        let now = last.map_or_else(Instant::now, |last| Instant::now().max(last + Duration::from_nanos(1)));
        turns(turn, now);
        *last = Some(now);
        (now, Moment(Some(now), *turn))
    }

    pub fn now() -> Moment {
        Moment::after(|_, _| {}).1
    }

    /// What `read` reads, with the moment of that: where a [`Moment::border`] comes meanwhile it is read again, so that both are on one
    /// side of it.
    pub fn of<T>(mut read: impl FnMut() -> T) -> (T, Moment) {
        loop {
            let (at, got) = (Moment::now(), read());
            if at.1.border == Moment::now().1.border {
                return (got, at);
            }
        }
    }

    /// Now, for what happens around the plug-ins and is put between what they do later ([`Course::with`]): what one did before is not
    /// taken together with what it does after.
    pub fn around() -> Moment {
        Moment::after(|turn, _| turn.around += 1).1
    }

    /// Now, which parts what was until then from what is later ([`Course::since`], [`Most::since`], [`Growth::since`]): nothing is counted
    /// over it.
    pub fn border() -> Instant {
        Moment::after(|turn, now| *turn = Turn { around: turn.around + 1, border: Some(now) }).0
    }

    /// It is known, and not after `then`.
    pub fn is_until(self, then: Instant) -> bool {
        self.0.is_some_and(|at| at <= then)
    }
}

impl From<Instant> for Moment {
    fn from(at: Instant) -> Moment {
        Moment(Some(at), Turn::default())
    }
}

impl PartialEq for Moment {
    fn eq(&self, _: &Moment) -> bool {
        true
    }
}

impl Eq for Moment {}

/// A trouble of its own, in this run of the program; the default is one of before. Whoever may tell of it again holds one, all of
/// which share the second.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Event(u64, Arc<()>);

impl Event {
    /// Another than any so far.
    pub fn new() -> Event {
        static LAST: AtomicU64 = AtomicU64::new(0);
        Event(LAST.fetch_add(1, Ordering::Relaxed) + 1, Arc::default())
    }

    /// Somebody else holds it too.
    fn is_held(&self) -> bool {
        Arc::strong_count(&self.1) > 1
    }
}

/// By what a text is known again: when it was written, in nanoseconds since 1970, and the digest of what of it is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wrote {
    pub at: u64,
    pub sum: [u8; 32],
}

/// One thing that happened.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    /// Seconds since 1970.
    pub at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub who: Option<Who>,
    pub did: Did,
    /// What it had after it, where that was read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has: Option<Has>,
    #[serde(skip)]
    pub moment: Moment,
}

impl Step {
    /// What happens now, which is `at` by the clock.
    pub fn new(at: u64, who: Option<Who>, did: Did, has: Option<Has>) -> Step {
        Step { at, who, did, has, moment: Moment::now() }
    }

    fn order(&self) -> (Option<Instant>, u64) {
        (self.moment.0, self.at)
    }

    /// Takes the one right `before` this in, where both are the same thing done: they are one step, and what it had is that of the
    /// last. Whether they are.
    fn joins(&mut self, before: &Step) -> bool {
        let (Did::Done { job, times, ms }, Did::Done { job: same, times: n, ms: x }) = (&mut self.did, before.did) else { return false };
        if *job != same || self.who != before.who {
            return false;
        }
        (*times, *ms) = (times.saturating_add(n), (*ms).max(x));
        true
    }
}

/// The last [`STEPS`] things that happened, the oldest first.
#[derive(Clone, Debug, Default)]
pub struct Course(Vec<Step>);

impl Course {
    /// Takes `step` in where it belongs: one may be heard of late. Where there are too many the first two that are the same thing done
    /// become one, if nothing happened around them in between; only where there are none the first of all goes. Nothing is heard of later
    /// that was between those two: what is done several times is only in a plug-in's own course, which takes each of its steps as it
    /// happens, under one lock. What is heard of late is for FinalTools' own courses, which have none of them.
    pub fn push(&mut self, step: Step) {
        self.0.insert(self.0.partition_point(|s| s.order() <= step.order()), step);
        if self.0.len() > HELD {
            let joined = (1..self.0.len()).find(|i| {
                let (before, rest) = self.0.split_at_mut(*i);
                let before = &before[i - 1];
                rest[0].moment.1 == before.moment.1 && rest[0].joins(before)
            });
            self.0.remove(joined.map_or(0, |i| i - 1));
        }
    }

    /// The last [`STEPS`] of both, in the order they happened.
    pub fn with(&self, other: &Course) -> Vec<Step> {
        let mut all: Vec<Step> = self.0.iter().chain(&other.0).cloned().collect();
        all.sort_by_key(Step::order);
        let mut all = in_a_row(all);
        all.split_off(all.len().saturating_sub(STEPS))
    }

    /// What happened until `then`. It is for the courses of FinalTools' own, in which nothing is done so often that several are one step.
    pub fn until(&self, then: Instant) -> Course {
        Course(self.0.iter().filter(|s| s.moment.0.is_none_or(|at| at <= then)).cloned().collect())
    }

    /// What happened after `then`.
    pub fn since(&self, then: Instant) -> Course {
        Course(self.0.iter().filter(|s| s.moment.0.is_some_and(|at| at > then)).cloned().collect())
    }

    /// Whether that was the last thing that happened.
    pub fn ends_with(&self, did: Did) -> bool {
        self.0.last().is_some_and(|s| s.did == did)
    }
}

/// The most something had, and when it was read last.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Most {
    all: Option<(u64, Instant)>,
    /// The same of what was read since this [`Moment::border`].
    new: Option<(u64, Instant)>,
    border: Option<Instant>,
    /// Nothing from before this border counts, whenever it is heard of ([`Most::since`]).
    from: Option<Instant>,
}

impl Most {
    pub fn read(&mut self, claimed: u64, at: Moment) {
        let Some(when) = at.0.filter(|_| at.1.border >= self.from) else { return };
        if self.border < at.1.border {
            (self.new, self.border) = (None, at.1.border);
        }
        // One of before the border may be heard of after it.
        let new = (self.border == at.1.border).then_some(&mut self.new);
        for most in [Some(&mut self.all), new].into_iter().flatten() {
            *most = Some(most.map_or((claimed, when), |(most, last)| (most.max(claimed), last.max(when))));
        }
    }

    /// Of what was read after `then`, the last border.
    pub fn since(&self, then: Instant) -> Most {
        let new = self.new.filter(|_| self.border >= Some(then));
        Most { all: new, new, border: self.border.max(Some(then)), from: Some(then) }
    }

    pub fn get(&self) -> Option<(u64, Instant)> {
        self.all
    }
}

/// Whether `c` may make another line, or is none that is shown.
fn breaks(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')
}

/// The same thing done several times in a row is one step, and what it had is that of the last.
fn in_a_row(all: impl IntoIterator<Item = Step>) -> Vec<Step> {
    let mut out: Vec<Step> = Vec::new();
    for mut step in all {
        if out.last().is_some_and(|before| step.joins(before)) {
            out.pop();
        }
        out.push(step);
    }
    out
}

/// What is left after the same thing was done several times in a row: a memory that grows each time.
#[derive(Clone, Debug, Default)]
pub struct Growth {
    all: Vec<Each>,
    /// Nothing from before this border counts, whenever it is heard of ([`Growth::since`]).
    from: Option<Instant>,
}

/// One thing that was done over and over. What is heard of late counts where it was.
#[derive(Clone, Debug)]
struct Each {
    what: Over,
    /// Of the last one that is counted in `all`: what was before it says nothing any more.
    until: Moment,
    all: Left,
    /// The same with what was done since the [`Moment::border`] of `until` alone.
    new: Left,
    /// Those after that, in the order they were done.
    last: VecDeque<(Moment, Option<u64>)>,
}

/// So many of each thing are held for one that is heard of late. They are read one after another, so it is never far behind.
const BEHIND: usize = 32;

/// What it had after the last one, where that is known, how many left something in a row, and how much.
#[derive(Clone, Copy, Debug, Default)]
struct Left {
    claimed: Option<u64>,
    times: u32,
    left: u64,
}

impl Left {
    fn did(&mut self, claimed: Option<u64>) {
        let more = claimed.zip(self.claimed).map_or(0, |(now, before)| now.saturating_sub(before));
        *self = if more > LEFT { Left { claimed, times: self.times + 1, left: self.left + more } } else { Left { claimed, ..Left::default() } };
    }

    /// What it had, as if nothing was done yet.
    fn uncounted(self) -> Left {
        Left { claimed: self.claimed, ..Left::default() }
    }
}

impl Each {
    /// Counts the first of those that are held.
    fn settle(&mut self) {
        let Some((at, claimed)) = self.last.pop_front() else { return };
        if self.until.1.border < at.1.border {
            self.new = self.all.uncounted();
        }
        self.until = at;
        self.all.did(claimed);
        self.new.did(claimed);
    }

    /// With those that are held.
    fn whole(&self) -> Left {
        let mut all = self.all;
        self.last.iter().for_each(|(_, claimed)| all.did(*claimed));
        all
    }
}

/// What was done over and over.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Over {
    /// Its panel opened and closed.
    Panel,
    /// Its window.
    Window,
    Job(Job),
}

impl Growth {
    /// It did `what`, and has `claimed` after it `at` that moment. Where that is not known, what was before says nothing of each time.
    pub fn did(&mut self, what: Over, claimed: Option<u64>, at: Moment) {
        if at.1.border < self.from {
            return;
        }
        let i = self.all.iter().position(|e| e.what == what).unwrap_or_else(|| {
            self.all.push(Each { what, until: Moment::default(), all: Left::default(), new: Left::default(), last: VecDeque::new() });
            self.all.len() - 1
        });
        let each = &mut self.all[i];
        // What is of one moment stands on its side of the border.
        let order = |at: Moment| (at.0, at.1.border);
        if order(at) < order(each.until) {
            return;
        }
        each.last.insert(each.last.partition_point(|(when, _)| order(*when) <= order(at)), (at, claimed));
        if each.last.len() > BEHIND {
            each.settle();
        }
    }

    /// With what was done after `then`, the last border, alone.
    pub fn since(&self, then: Instant) -> Growth {
        let mut all = self.all.clone();
        for each in &mut all {
            while each.last.front().is_some_and(|(at, _)| at.1.border < Some(then)) {
                each.settle();
            }
            each.all = if each.until.1.border >= Some(then) { each.new } else { each.all.uncounted() };
            each.new = each.all;
        }
        Growth { all, from: Some(then) }
    }

    /// The one that left most, if it did at least twice. A panel's or a window's goes before what was done in it.
    pub fn clue(&self) -> Option<Clue> {
        let grown = self.all.iter().map(|e| (e.what, e.whole())).filter(|(_, l)| l.times >= 2);
        let (what, Left { times, left, .. }) = grown.max_by_key(|(what, l)| (!matches!(what, Over::Job(_)), l.left))?;
        Some(Clue::Grows { what, times, each: left / u64::from(times) })
    }
}

/// 线索: what the numbers say by themselves (REQ-464 ③).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Clue {
    /// Each time it did this, so many bytes more stayed on the average.
    Grows { what: Over, times: u32, each: u64 },
}

impl Clue {
    fn says(self) -> String {
        let Clue::Grows { what, times, each } = self;
        let each = bytes(each);
        match what {
            Over::Panel => trf!("每次打开再关闭面板，多留约 {each}，{times} 次都这样", "Each time its panel was opened and closed, about {each} stayed, {times} times in a row"),
            Over::Window => trf!("每次打开再关闭窗口，多留约 {each}，{times} 次都这样", "Each time its window was opened and closed, about {each} stayed, {times} times in a row"),
            Over::Job(job) => trf!("每次处理{}，多留约 {each}，{times} 次都这样", "After each time it handled {}, about {each} stayed, {times} times in a row", job.name()),
        }
    }
}

/// What is wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Trouble {
    /// More than twice the limit is in memory, since then. In bytes.
    Memory { used: u64, limit: u64, since: u64 },
    /// So many thousandths of one processor while it rested, over so many seconds.
    Processor { share: u32, over: u64, since: u64 },
    /// It quit on its own: with this, after so many seconds, so often in a row. Or it was ended for what it `sent`, which was no
    /// message FinalTools could take.
    Quit { code: Option<u32>, ran: u64, row: u32, sent: bool },
    /// It was ended for not answering while it was at this, after so many milliseconds.
    Hung { job: Option<Job>, ms: u64 },
    /// It did not come as far as to answer once.
    NotStarted { code: Option<u32>, row: u32 },
    /// The file search runs, and can't use the folder for its index.
    NoFolder,
}

impl Trouble {
    /// Whether it happened the same way, as [`Record::alike`] counts it.
    fn is_alike(&self, other: &Trouble) -> bool {
        match (self, other) {
            (Trouble::Hung { job: a, .. }, Trouble::Hung { job: b, .. }) => a == b,
            (Trouble::Quit { code: a, .. }, Trouble::Quit { code: b, .. }) | (Trouble::NotStarted { code: a, .. }, Trouble::NotStarted { code: b, .. }) => a == b,
            _ => false,
        }
    }

    /// Whether both are of one kind, and so one record (REQ-464 ④).
    pub fn same(&self, other: &Trouble) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }

    /// Whether it stopped, and did not only use much.
    pub fn is_end(&self) -> bool {
        matches!(self, Trouble::Quit { .. } | Trouble::Hung { .. } | Trouble::NotStarted { .. })
    }

    /// In one line, for a page.
    pub fn short(&self) -> String {
        match *self {
            Trouble::Memory { used, limit, .. } => trf!("实际占用 {}，正常在 {} 以内", "{} in use; up to {} is normal", bytes(used), bytes(limit)),
            Trouble::Processor { share, .. } => trf!("休息时用了一个处理器核心的 {}", "It used {} of one processor core at rest", percent(share)),
            Trouble::Quit { .. } => tr!("意外退出", "Quit unexpectedly").into(),
            Trouble::Hung { .. } => tr!("没有反应，已经结束", "Stopped responding and was ended").into(),
            Trouble::NotStarted { .. } => tr!("没有启动成功", "Could not start").into(),
            Trouble::NoFolder => tr!("存放索引的文件夹不能使用", "The folder for its index can’t be used").into(),
        }
    }

    fn says(&self, now: u64) -> String {
        let row = |row: u32| if row > 1 { trf!("，连续 {row} 次", ", {row} times in a row") } else { String::new() };
        let code = |code: Option<u32>| match code {
            // What Windows itself ends a program with is known by its hexadecimal form.
            Some(c) if c >= 0x8000_0000 => trf!("退出代码 0x{c:08X}", "exit code 0x{c:08X}"),
            Some(c) => trf!("退出代码 {c}", "exit code {c}"),
            None => tr!("没有退出代码", "no exit code").into(),
        };
        match *self {
            Trouble::Memory { used, limit, since } => trf!("实际占用 {}，上限 {}\n{}开始超过上限的两倍", "{} in use; the limit is {}\nMore than twice the limit since {}", bytes(used), bytes(limit), ago(now, since)),
            Trouble::Processor { share, over, since } => trf!("休息时用了一个处理器核心的 {}，是 {} 的平均\n{}开始", "It used {} of one processor core at rest, averaged over {}\nSince {}", percent(share), span(over.saturating_mul(1000)), ago(now, since)),
            Trouble::Quit { ran, row: n, sent: true, .. } => trf!("发来的内容不合规定，被本程序结束\n这次运行了 {}{}", "FinalTools ended it for a message it could not take\nIt had run for {}{}", span(ran.saturating_mul(1000)), row(n)),
            Trouble::Quit { code: c, ran, row: n, .. } => trf!("意外退出，{}\n这次运行了 {}{}", "Quit unexpectedly, {}\nIt had run for {}{}", code(c), span(ran.saturating_mul(1000)), row(n)),
            Trouble::Hung { job: Some(job), ms } => trf!("没有反应，已经结束\n当时在处理{}，等了 {}", "Stopped responding and was ended\nIt was at {} for {}", job.name(), span(ms)),
            Trouble::Hung { job: None, ms } => trf!("没有反应，已经结束\n等了 {}", "Stopped responding and was ended\nAfter {}", span(ms)),
            Trouble::NotStarted { code: c, row: n } => trf!("没有启动成功，{}{}", "Could not start, {}{}", code(c), row(n)),
            Trouble::NoFolder => self.short(),
        }
    }
}

/// What the memory is made of, and how much of other things there is (REQ-464 ②). In bytes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Made {
    pub large: u64,
    pub small: u64,
    pub code: u64,
    pub other: u64,
    pub largest: Vec<u64>,
    pub threads: u32,
    pub handles: u32,
    pub objects: u32,
}

/// One process of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Process {
    /// None for one whose name is not told ([`Process::new`]).
    pub name: Option<String>,
    /// It is the plug-in's own program, which is said also where its name is not.
    #[serde(default)]
    pub own: bool,
    pub claimed: u64,
    pub used: u64,
}

impl Process {
    /// `name` is the file name of its program. It is kept only where it is the plug-in's `own` or one on the list that is the same
    /// for everybody (REQ-465 ③).
    pub fn new(name: &str, own: Option<&str>, claimed: u64, used: u64) -> Process {
        let own = own.filter(|o| o.eq_ignore_ascii_case(name) && !name.contains(breaks));
        Process { name: own.or_else(|| known(name)).map(str::to_string), own: own.is_some(), claimed, used }
    }

    /// As a file had it: it has no name but one [`Process::new`] keeps. `program` is the plug-in's own as its folder says it now.
    fn checked(&self, part: &Part, program: Option<&str>) -> Process {
        let own = self.own && matches!(part, Part::Plugin(_));
        let named = Process::new(self.name.as_deref().unwrap_or_default(), program, self.claimed, self.used);
        Process { own: own || named.own, ..named }
    }

    fn told(&self) -> &str {
        self.name.as_deref().unwrap_or(if self.own { tr!("它自己的程序", "Its own program") } else { tr!("其他程序", "Another program") })
    }
}

/// The most a version of a plug-in had at rest (REQ-466).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct High {
    pub version: String,
    pub claimed: u64,
    /// When it was seen last.
    #[serde(skip)]
    pub moment: Moment,
    #[serde(skip)]
    seen: Seen,
}

/// What was read of it in this run of the program, in that order, each with when that was. What was read longer ago than anything is heard
/// of late is one, as is what the file had. It makes no two [`High`]s different.
#[derive(Clone, Debug, Default)]
struct Seen {
    before: Option<(u64, Moment)>,
    all: Vec<(u64, Moment)>,
}

impl PartialEq for Seen {
    fn eq(&self, _: &Seen) -> bool {
        true
    }
}

impl Eq for Seen {}

/// Nothing is heard of later than this after it happened: what is looked into takes a moment, and the window hears of all else at once.
/// A plug-in rests and fails so seldom that what there is in that time takes no room worth a bound.
const LATE: Duration = Duration::from_secs(600);

/// Whether nothing of `when` or before it is heard of any more once `newest` was.
fn is_settled(when: Moment, newest: Moment) -> bool {
    match (when.0, newest.0) {
        (Some(when), Some(newest)) => newest.saturating_duration_since(when) > LATE,
        (when, _) => when.is_none(),
    }
}

impl High {
    fn new(version: &str, claimed: u64, at: Moment) -> High {
        High { version: version.to_string(), claimed, moment: at, seen: Seen { before: None, all: vec![(claimed, at)] } }
    }

    fn read(&mut self, claimed: u64, at: Moment) {
        let seen = &mut self.seen;
        if seen.before.is_none() && seen.all.is_empty() {
            seen.before = Some((self.claimed, self.moment));
        }
        seen.all.insert(seen.all.partition_point(|(_, when)| when.0 <= at.0), (claimed, at));
        self.claimed = self.claimed.max(claimed);
        if self.moment.0 < at.0 {
            self.moment = at;
        }
    }

    /// Puts together what is settled as of `newest`.
    fn settle(&mut self, newest: Moment) {
        let Seen { before, all } = &mut self.seen;
        let settled = all.iter().take_while(|(_, when)| is_settled(*when, newest)).count();
        for (claimed, when) in all.drain(..settled) {
            *before = Some(before.map_or((claimed, when), |(most, last)| (most.max(claimed), if last.0 < when.0 { when } else { last })));
        }
    }

    /// As it was `then`, seen last until then; none where nothing is known of it until then.
    fn until(&self, then: Moment) -> Option<High> {
        let Seen { before, all } = &self.seen;
        let known = (before.is_none() && all.is_empty()).then_some((self.claimed, self.moment));
        let until = known.iter().chain(before).chain(all).filter(|(_, when)| when.0 <= then.0);
        let (claimed, moment) = until.copied().reduce(|(most, _), (claimed, when)| (most.max(claimed), when))?;
        Some(High { version: self.version.clone(), claimed, moment, seen: Seen::default() })
    }
}

/// One 异常记录.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub part: Part,
    pub name: Name,
    /// Of what it is about, and of FinalTools.
    pub version: String,
    pub app: String,
    pub windows: [u32; 4],
    /// The memory of the computer, in bytes.
    pub installed: u64,
    /// Seconds since 1970, of the last time.
    pub at: u64,
    pub times: u32,
    pub trouble: Trouble,
    /// How often in a row, this time included, it was the same down to the code it ended with, or what it was at.
    pub alike: u32,
    pub clue: Option<Clue>,
    /// The version before and this one.
    pub highs: Vec<High>,
    pub made: Option<Made>,
    /// The same just after it started, for a plug-in.
    pub first: Option<Made>,
    pub processes: Vec<Process>,
    pub course: Vec<Step>,
    /// The plug-in wrote a text of its own about this failure, which is known again by this. It is not told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wrote: Option<Wrote>,
    /// Which trouble it is, in this run of the program: what is told of one a second time is no second one.
    #[serde(skip)]
    pub event: Event,
    #[serde(skip)]
    pub ways: Ways,
    /// What the program did not see happen itself, since it started, is from before all it did see, whatever the clock was set to.
    #[serde(skip)]
    pub moment: Moment,
}

/// How it happened each time, in this run of the program, in that order: one may be heard of late. Each with how often it was so in a
/// row, which is more than once only for what the file had, and the number of its event, by which one that is told of again is known:
/// the event itself would be held by this. It makes no two records different.
#[derive(Clone, Debug, Default)]
pub struct Ways(Vec<(Moment, Trouble, u32, u64)>);

impl PartialEq for Ways {
    fn eq(&self, _: &Ways) -> bool {
        true
    }
}

impl Eq for Ways {}

impl Ways {
    /// That of `event` is told of again, as of `at`: it is where the later of both is, and no more than it was.
    fn again(&mut self, at: Moment, trouble: Trouble, event: &Event) {
        let Some(i) = self.0.iter().position(|(when, .., e)| *e == event.0 && when.0 < at.0) else { return };
        let (when, was, times, _) = self.0.remove(i);
        // Those that were put together with it stay where they were.
        if times > 1 {
            self.0.insert(i, (when, was, times - 1, 0));
        }
        self.add(at, trouble, 1, event);
    }

    fn add(&mut self, at: Moment, trouble: Trouble, times: u32, event: &Event) {
        let all = &mut self.0;
        all.insert(all.partition_point(|(when, ..)| when.0 <= at.0), (at, trouble, times, event.0));
        // Nothing comes between two that are both settled: what was alike stays counted.
        let newest = all[all.len() - 1].0;
        let settled = all.iter().take_while(|(when, ..)| is_settled(*when, newest)).count().saturating_sub(1);
        for i in 0..settled {
            if all[i].1.is_alike(&all[i + 1].1) {
                all[i + 1].2 = all[i + 1].2.saturating_add(all[i].2);
            }
        }
        all.drain(..settled);
    }

    /// How often in a row it was as it was last.
    fn alike(&self) -> u32 {
        let mut before = self.0.iter().rev();
        let Some((_, last, times, _)) = before.next() else { return 1 };
        before.take_while(|(_, trouble, ..)| trouble.is_alike(last)).fold(*times, |all, (_, _, times, _)| all.saturating_add(*times))
    }
}

impl Record {
    /// Whether both are kept as one (REQ-464 ④).
    pub fn same(&self, other: &Record) -> bool {
        (&self.part, &self.version) == (&other.part, &other.version) && self.trouble.same(&other.trouble)
    }

    /// 线索, in one line; none when the numbers say nothing by themselves.
    pub fn clue(&self) -> Option<String> {
        if let Some(clue) = self.clue {
            return Some(clue.says());
        }
        let times = self.alike;
        match self.trouble {
            Trouble::Hung { job: Some(job), .. } if times >= 2 => Some(trf!("最近 {times} 次都是在处理{}时没有反应", "The last {times} times it was at {} when it stopped responding", job.name())),
            Trouble::Quit { code: Some(_), .. } | Trouble::NotStarted { code: Some(_), .. } if times >= 2 => Some(trf!("最近 {times} 次的退出代码都一样", "The last {times} times it ended with the same code")),
            _ => None,
        }
    }

    /// The whole of it as it is shown and copied, to the letter, with how long ago things were at `now` (REQ-465 ②).
    pub fn text(&self, now: u64) -> String {
        let [a, b, build, d] = self.windows;
        let mut out = tr!("FinalTools 异常记录\n", "FinalTools problem report\n").to_string();
        let windows = format!("Windows {a}.{b}.{build}.{d}");
        let memory = if self.installed == 0 { String::new() } else { trf!(" · 内存 {} GB", " · {} GB of memory", self.installed.div_ceil(1 << 30)) };
        if let Part::Plugin(_) = self.part {
            out.push_str(&trf!("扩展「{}」{}\n", "Extension “{}” {}\n", self.name.here(), self.version));
            out.push_str(&format!("FinalTools {} · {windows}{memory}\n", self.app));
        } else {
            out.push_str(&format!("{} {}\n{windows}{memory}\n", self.name.here(), self.version));
        }
        out.push_str(&trf!("一共 {} 次，最近一次：{}\n", "{} time(s), the last: {}\n", self.times, ago(now, self.at)));
        let none = tr!("没有", "None");
        let mut block = |title: &str, text: &str| {
            let text = text.trim_end();
            out.push_str(&trf!("\n【{title}】\n{}\n", "\n[{title}]\n{}\n", if text.is_empty() { none } else { text }));
        };
        block(tr!("问题", "Problem"), &self.trouble.says(now));
        if let Some(clue) = self.clue() {
            block(tr!("线索", "Clue"), &clue);
        }
        if let [before, now] = &self.highs[..] {
            block(tr!("和上一版比较", "Compared with the version before"), &compared(before, now));
        }
        // One that ended could not be looked into any more: what it was as it started is still worth telling.
        let both: Vec<&Made> = self.first.iter().chain(&self.made).collect();
        let times = match (&self.first, &self.made) {
            (Some(_), Some(_)) => tr!("，刚启动 → 出问题时", ", just started → now"),
            (Some(_), None) => tr!("，只有刚启动时的", ", only as it had just started"),
            _ => "",
        };
        let row = |name: &str, of: &dyn Fn(&Made) -> String| match both.iter().map(|m| of(m)).collect::<Vec<_>>() {
            all if all.is_empty() => String::new(),
            all => trf!("{name}：{}\n", "{name}: {}\n", all.join(" → ")),
        };
        let mut text = [
            row(tr!("1 MB 以上的大块", "Blocks of 1 MB or more"), &|m| bytes(m.large)),
            row(tr!("小块", "Smaller blocks"), &|m| bytes(m.small)),
            row(tr!("程序文件", "Program files"), &|m| bytes(m.code)),
            row(tr!("其他", "Other"), &|m| bytes(m.other)),
        ]
        .concat();
        if let Some(largest) = both.last().map(|m| &m.largest).filter(|l| !l.is_empty()) {
            let all: Vec<String> = largest.iter().map(|b| bytes(*b)).collect();
            text.push_str(&trf!("最大的几块：{}\n", "The largest: {}\n", all.join(tr!("、", ", "))));
        }
        block(&format!("{}{times}", tr!("申请的内存由什么组成", "What the reserved memory is made of")), &text);
        let text = [
            row(tr!("线程", "Threads"), &|m| m.threads.to_string()),
            row(tr!("句柄", "Handles"), &|m| m.handles.to_string()),
            row(tr!("窗口与图形对象", "Windows and drawing objects"), &|m| m.objects.to_string()),
        ]
        .concat();
        block(&format!("{}{times}", tr!("资源", "Resources")), &text);
        let all: Vec<String> = self.processes.iter().map(|p| trf!("{}：申请 {}，实际占用 {}", "{}: {} reserved, {} in use", p.told(), bytes(p.claimed), bytes(p.used))).collect();
        block(tr!("进程", "Processes"), &all.join("\n"));
        if self.trouble.is_end() && matches!(self.part, Part::Plugin(_)) {
            block(tr!("出错处与调用经过", "Where it failed"), tr!("没有，这个扩展没有给出", "None, the extension gave none"));
        }
        let all: Vec<String> = self.course.iter().rev().map(|s| told(s, now)).collect();
        block(tr!("经过，最近的在前", "What happened, the latest first"), &all.join("\n"));
        out
    }

    /// Held to what this program writes: whatever wrote it, nothing in it makes other lines or is longer than it may be.
    fn is_sound(&self) -> bool {
        let plain = |t: &str| t.chars().count() <= 64 && !t.contains(breaks);
        let named = |n: &Name| plain(&n.zh) && plain(&n.en);
        named(&self.name)
            && plain(&self.version)
            && plain(&self.app)
            && (1..=self.times).contains(&self.alike)
            && self.highs.len() <= 2
            && self.highs.iter().all(|h| plain(&h.version))
            && self.processes.len() <= PROCESSES
            && self.course.len() <= STEPS
            && self.course.iter().all(|s| !matches!(&s.who, Some(Who::Listed(n)) if !named(n)))
            && self.made.iter().chain(&self.first).all(|m| m.largest.len() <= 16)
    }
}

/// Both versions' most, as a page and a record say it.
pub fn compared(before: &High, now: &High) -> String {
    trf!("休息时申请的内存：{} 最高 {}，{} 最高 {}", "Reserved memory at rest: {} at most {}, {} at most {}", before.version, bytes(before.claimed), now.version, bytes(now.claimed))
}

fn told(s: &Step, now: u64) -> String {
    let who = match &s.who {
        None => String::new(),
        Some(Who::Listed(name)) => trf!("「{}」", "“{}”: ", name.here()),
        Some(Who::Other) => tr!("一个扩展：", "An extension: ").into(),
    };
    let after = s.has.map_or(String::new(), |has| trf!("，之后实际占用 {}，申请 {}", ", then {} in use, {} reserved", bytes(has.used), bytes(has.claimed)));
    trf!("{}：{who}{}{after}", "{}: {who}{}{after}", ago(now, s.at), s.did.says())
}

/// Bytes as MB, with one digit after the point while there are few.
pub fn bytes(b: u64) -> String {
    // A file may hold any number.
    let of = |n: u128| ((n + u128::from(MB) / 2) / u128::from(MB)) as u64;
    let tenths = of(u128::from(b) * 10);
    // A limit is whole, and is said so.
    if tenths < 1000 && !b.is_multiple_of(MB) {
        format!("{}.{} MB", tenths / 10, tenths % 10)
    } else {
        format!("{} MB", grouped(of(b.into())))
    }
}

fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Thousandths as a percentage.
pub fn percent(thousandths: u32) -> String {
    format!("{}.{}%", thousandths / 10, thousandths % 10)
}

/// How long ago `then` was at `now`, in seconds since 1970. One from the future, after the clock was set back, is just now.
pub fn ago(now: u64, then: u64) -> String {
    match now.saturating_sub(then) {
        ..=4 => tr!("刚刚", "just now").into(),
        s @ 5..=59 => trf!("{s} 秒前", "{s} s ago"),
        s @ 60..=3599 => trf!("{} 分钟前", "{} min ago", s / 60),
        s @ 3600..=86_399 => trf!("{} 小时前", "{} h ago", s / 3600),
        s => trf!("{} 天前", "{} d ago", s / 86_400),
    }
}

/// So many milliseconds.
fn span(ms: u64) -> String {
    match ms {
        ..=999 => trf!("{ms} 毫秒", "{ms} ms"),
        1000..=59_999 => trf!("{} 秒", "{} s", ms / 1000),
        60_000..=3_599_999 => trf!("{} 分钟", "{} min", ms / 60_000),
        _ => trf!("{} 小时 {} 分钟", "{} h {} min", ms / 3_600_000, ms % 3_600_000 / 60_000),
    }
}

/// What is kept: the records, the newest first, and the most each plug-in had at rest, the version before first.
/// Whoever writes it takes `records` and [`Kept::last_two`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    pub records: Vec<Record>,
    /// In this run of the program all there were, as one may be heard of late, and the person may go back to it: those of the file first, as
    /// they stood there. They are as many as were installed meanwhile ([`Kept::last_two`]).
    pub highs: BTreeMap<String, Vec<High>>,
    /// The events that were counted, of any record: one may be told of again, after however many others. One that nobody holds any
    /// more will not be.
    pub counted: BTreeSet<Event>,
    /// Those that had to go for newer ones in this run of the program: one of them is counted on, as one may be heard of late. There
    /// is at most one of each kind, and none is shown or written.
    pub over: Vec<Record>,
}

/// The two that were seen last, in that order.
fn last_two(all: &[High]) -> Vec<&High> {
    let mut all: Vec<&High> = all.iter().collect();
    all.sort_by_key(|h| h.moment.0);
    all.split_off(all.len().saturating_sub(2))
}

/// [`Kept::both`]
fn both(all: &[High], version: &str, then: Moment) -> Vec<High> {
    let (mut now, before): (Vec<High>, Vec<High>) = all.iter().filter_map(|h| h.until(then)).partition(|h| h.version == version);
    // Of those of the file the last: none was seen since.
    match (now.pop(), before.into_iter().max_by_key(|h| h.moment.0)) {
        (Some(now), Some(before)) => vec![before, now],
        _ => Vec::new(),
    }
}

impl Kept {
    /// What a file held, with what this program never wrote left out. `program` says what the program of a plug-in is called.
    pub fn checked(mut self, now: u64, program: impl Fn(&str) -> Option<String>) -> Kept {
        // Of those that are one and the same the first, which is the newest as they are written.
        let mut kept: Vec<Record> = Vec::new();
        for r in self.records {
            if kept.len() < KEPT && r.is_sound() && now.saturating_sub(r.at) <= KEPT_SECS && !kept.iter().any(|k| k.same(&r)) {
                kept.push(r);
            }
        }
        self.records = kept;
        for r in &mut self.records {
            let asks = r.processes.iter().any(|p| p.name.as_ref().is_some_and(|n| known(n).is_none()));
            let program = match &r.part {
                Part::Plugin(id) if asks => program(id),
                _ => None,
            };
            r.processes = r.processes.iter().map(|p| p.checked(&r.part, program.as_deref())).collect();
        }
        // Each version is there once, or nobody could tell which of them counts.
        self.highs.retain(|id, all| (all.len() == 1 || matches!(&all[..], [a, b] if a.version != b.version)) && id.len() <= 64 && all.iter().all(|h| h.version.len() <= 64 && !h.version.contains(breaks)));
        while self.highs.len() > PLUGINS {
            self.highs.pop_last();
        }
        self.tidy(now);
        self
    }

    /// Takes `new` in. One that is kept already becomes what this one says, and counts one more unless it is about
    /// the same event. One from before the one that is kept, which took longer to be looked into, only counts.
    pub fn take(&mut self, mut new: Record, now: u64) {
        (new.times, new.alike, new.ways) = (1, 1, Ways::default());
        new.ways.add(new.moment, new.trouble, 1, &new.event);
        new.processes.truncate(PROCESSES);
        let cut = new.course.len().saturating_sub(STEPS);
        new.course.drain(..cut);
        // One that is too old to be kept counts for nothing.
        self.tidy(now);
        if now.saturating_sub(new.at) > KEPT_SECS {
            return;
        }
        self.counted.retain(Event::is_held);
        let one = u32::from(self.counted.insert(new.event.clone()));
        let mut over = false;
        let kept = [(&mut self.records, false), (&mut self.over, true)].into_iter().find_map(|(all, over)| Some((all.remove(all.iter().position(|r| r.same(&new))?), over)));
        if let Some((mut old, was_over)) = kept {
            let mut ways = std::mem::take(&mut old.ways);
            if ways.0.is_empty() {
                ways.add(old.moment, old.trouble, old.alike, &old.event);
            }
            if one > 0 {
                ways.add(new.moment, new.trouble, 1, &new.event);
            } else {
                ways.again(new.moment, new.trouble, &new.event);
            }
            let (times, alike) = (old.times.saturating_add(one), ways.alike());
            // The same told of again, and without what was found in its memory then.
            // One that had to go for newer ones comes back for what is newer yet, also where there is room by now.
            over = was_over && new.moment.0 <= old.moment.0;
            let again = new.event == old.event && new.moment.0 == old.moment.0;
            let says_less = again && new.made.is_none() && old.made.is_some();
            if says_less || new.moment.0 < old.moment.0 {
                std::mem::swap(&mut new, &mut old);
            }
            // What was heard of the versions since stays too ([`Kept::rested`]).
            if again && new.highs.is_empty() {
                new.highs = old.highs;
            }
            (new.times, new.alike, new.ways) = (times, alike, ways);
        }
        if over {
            self.over.push(new);
        } else {
            self.records.insert(0, new);
        }
        self.tidy(now);
    }

    /// Drops what is too old or too many (REQ-464 ④); whether there was any.
    pub fn tidy(&mut self, now: u64) -> bool {
        let before = self.records.len();
        for all in [&mut self.records, &mut self.over] {
            all.retain(|r| now.saturating_sub(r.at) <= KEPT_SECS);
        }
        // Those from the file stay as they stood there, after all that were seen since.
        self.records.sort_by_key(|r| std::cmp::Reverse(r.moment.0));
        self.over.extend(self.records.drain(KEPT.min(self.records.len())..));
        self.records.len() != before
    }

    /// What of [`Kept::highs`] is for the file.
    pub fn last_two(&self) -> BTreeMap<&str, Vec<&High>> {
        self.highs.iter().map(|(id, all)| (id.as_str(), last_two(all))).collect()
    }

    /// Plug-in `id`, in this version, had `claimed` at rest at `at`; whether that changes anything of the two versions that were seen
    /// last, or of a record. A record says what there was until then, whatever is heard of first. Of more plug-ins than [`PLUGINS`]
    /// nothing is kept.
    pub fn rested(&mut self, id: &str, version: &str, claimed: u64, at: Moment) -> bool {
        if self.highs.len() >= PLUGINS && !self.highs.contains_key(id) {
            return false;
        }
        let all = self.highs.entry(id.to_string()).or_default();
        let before = all.clone();
        match all.iter_mut().find(|h| h.version == version) {
            Some(h) => h.read(claimed, at),
            None => all.push(High::new(version, claimed, at)),
        }
        let newest = all.iter().map(|h| h.moment).max_by_key(|m| m.0).unwrap_or(at);
        all.iter_mut().for_each(|h| h.settle(newest));
        let mut changes = last_two(all) != last_two(&before);
        for r in self.records.iter_mut().chain(&mut self.over) {
            if at.0 > r.moment.0 || !matches!(&r.part, Part::Plugin(of) if of == id) {
                continue;
            }
            let highs = both(all, &r.version, r.moment);
            if !highs.is_empty() && highs != r.highs {
                (r.highs, changes) = (highs, true);
            }
        }
        changes
    }

    /// Of plug-in `id` the version before and this `version`, in that order, with what each had at most until `then`, whatever is known
    /// of them since; nothing where one of them was not known then.
    pub fn both(&self, id: &str, version: &str, then: Moment) -> Vec<High> {
        self.highs.get(id).map(|all| both(all, version, then)).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::{with, Lang};

    const SECOND: Duration = Duration::from_secs(1);

    /// All of it in memory.
    fn has(mb: u64) -> Has {
        Has { claimed: mb * MB, used: mb * MB }
    }

    fn step(at: u64, did: Did, mb: u64) -> Step {
        Step { at, who: None, did, has: Some(has(mb)), moment: Moment::default() }
    }

    /// So many seconds after a first moment.
    fn moment(at: u64) -> Moment {
        static FIRST: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        (*FIRST.get_or_init(Instant::now) + SECOND * at as u32).into()
    }

    fn record(trouble: Trouble, at: u64) -> Record {
        Record {
            part: Part::Plugin("echo".into()),
            name: Name { zh: "回声".into(), en: "Echo".into() },
            version: "1.0.0".into(),
            app: "0.22.0".into(),
            windows: [10, 0, 26300, 1],
            installed: (32 << 30) - 5,
            at,
            times: 1,
            trouble,
            alike: 1,
            clue: None,
            highs: Vec::new(),
            made: None,
            first: None,
            processes: Vec::new(),
            course: Vec::new(),
            wrote: None,
            event: Event::new(),
            moment: moment(at),
            ways: Ways::default(),
        }
    }

    fn quit(code: u32) -> Trouble {
        Trouble::Quit { code: Some(code), ran: 180, row: 2, sent: false }
    }

    #[test]
    fn past_the_limit_is_high_and_past_twice_that_unwell() {
        for (mb, is) in [(0, State::Well), (10, State::Well), (11, State::High), (20, State::High), (21, State::Unwell)] {
            assert_eq!(of_memory(mb * MB, 10 * MB), is, "{mb}");
        }
        assert_eq!(of_memory(10 * MB + 1, 10 * MB), State::High);
        for (ms, is) in [(0, State::Well), (6_000, State::Well), (6_060, State::High), (30_000, State::High), (30_060, State::Unwell)] {
            assert_eq!(of_processor(Duration::from_millis(ms), RESTS).0, is, "{ms}");
        }
        assert!(State::Unwell > State::High && State::High > State::Well && State::Well > State::Unjudged);
    }

    /// K-501, K-502 (REQ-462 ⑦): it rises at least five times and by more than the limit in all, and five times not ends it.
    #[test]
    fn what_goes_on_rising_is_told_until_it_stops() {
        let t = Instant::now();
        let run = |all: &[u64]| {
            let mut climb = Climb::default();
            all.iter().enumerate().for_each(|(i, tenths)| climb.read(tenths * MB / 10, t + i as u32 * RESTS));
            climb.is_over(10 * MB).map(|c| (c.from * 10 / MB, c.to * 10 / MB, c.times))
        };
        assert_eq!((run(&[]), run(&[50]), run(&[50, 80, 110, 140, 170])), (None, None, None), "four times");
        assert_eq!(run(&[50, 80, 110, 140, 170, 200]), Some((50, 200, 5)));
        assert_eq!(run(&[50, 80, 110, 140, 170, 200, 200, 200, 203, 197]), Some((50, 200, 5)), "four times not");
        assert_eq!(run(&[50, 80, 110, 140, 170, 200, 200, 200, 200, 200, 200]), None);
        // From then on it is as if that was all there ever was.
        let over = [50, 80, 110, 140, 170, 200, 200, 200, 200, 200, 200, 230, 260, 290, 320];
        assert_eq!(run(&over), None);
        assert_eq!(run(&[&over[..], &[350]].concat()), Some((200, 350, 5)));
        // Once by much is none, nor is often by little: what it may have is the measure of both.
        assert_eq!(run(&[50, 550, 550, 550, 550, 550, 550]), None);
        assert_eq!(run(&[50, 60, 70, 80, 90, 100, 110, 120, 130, 140, 150]), None, "by its limit, not by more");
        assert_eq!(run(&[50, 60, 70, 80, 90, 100, 110, 120, 130, 140, 150, 160]), Some((50, 160, 11)));
        // Half a megabyte is no step, and many of them are some.
        assert_eq!(run(&[50, 55, 60, 65, 70, 75, 80]), None);
        // It may pause in between, and begins again where it falls.
        assert_eq!(run(&[50, 80, 80, 80, 110, 140, 138, 170, 200]), Some((50, 200, 5)));
        assert_eq!(run(&[50, 80, 110, 140, 170, 200, 190]), None);
        assert_eq!(run(&[50, 80, 110, 140, 20, 170, 200, 230]), None);
        // However often it is read within a minute, that is once.
        let mut climb = Climb::default();
        for s in 0..120 {
            climb.read(s * 3 * MB, t + s as u32 * SECOND);
        }
        assert_eq!(climb, Climb { at: Some(t + RESTS), from: 0, last: 180 * MB, rises: 1, still: 0 });
        // It is 偏高 by that alone.
        let judged = Judged { has: has(1), memory: State::Well, climbed: None, processor: (State::Well, 0), over: RESTS };
        assert_eq!(judged.state(), State::Well);
        assert_eq!(Judged { climbed: Some(Climbed { from: 0, to: 11 * MB, times: 5 }), ..judged }.state(), State::High);
    }

    /// K-500: what is only reserved is no trouble.
    #[test]
    fn what_is_not_in_memory_is_not_held_against_it() {
        let t = Instant::now();
        let mut rest = Rest::new(t, SECOND);
        let now = rest.judge(t + RESTS, Has { claimed: 200 * MB, used: 5 * MB }, SECOND, 10 * MB).unwrap();
        assert_eq!((now.state(), now.has.claimed), (State::Well, 200 * MB));
    }

    /// K-494, with the page read every two seconds: the average goes back to the last time it was taken, not to the last look.
    #[test]
    fn one_that_rests_is_judged_after_a_minute_and_then_by_each_minute() {
        let t = Instant::now();
        let mut rest = Rest::new(t, SECOND);
        assert_eq!(rest.judge(t + 59 * SECOND, has(5), 60 * SECOND, 10 * MB), None);
        let mut now = rest.judge(t + 60 * SECOND, has(5), 49 * SECOND, 10 * MB).unwrap();
        assert_eq!((now.state(), now.memory, now.processor), (State::Unwell, State::Well, (State::Unwell, 800)));
        // It does nothing from here on.
        for s in (62..120).step_by(2) {
            now = rest.judge(t + s * SECOND, has(30), 49 * SECOND, 10 * MB).unwrap();
            assert_eq!((now.memory, now.processor.1), (State::Unwell, 800), "{s}");
        }
        now = rest.judge(t + 120 * SECOND, has(5), 49 * SECOND, 10 * MB).unwrap();
        assert_eq!((now.state(), now.processor.1), (State::Well, 0));
    }

    #[test]
    fn what_is_done_over_and_over_is_one_step_and_the_oldest_go() {
        let mut course = Course::default();
        for at in 1..=3 {
            course.push(step(at, Did::Done { job: Job::Input, times: 1, ms: 10 * (4 - at) }, at));
        }
        let all = |course: &Course| course.with(&Course::default());
        // What it had after the last one is not what it had after the one before.
        let mut unread = course.clone();
        unread.push(Step { has: None, ..step(4, Did::Done { job: Job::Input, times: 1, ms: 1 }, 0) });
        assert_eq!(all(&unread), [Step { has: None, ..step(4, Did::Done { job: Job::Input, times: 4, ms: 30 }, 0) }]);
        course.push(step(4, Did::PanelClosed, 9));
        assert_eq!(all(&course), [step(3, Did::Done { job: Job::Input, times: 3, ms: 30 }, 3), step(4, Did::PanelClosed, 9)]);
        for at in 0..60 {
            course.push(step(10 + at, if at % 2 == 0 { Did::PanelOpened } else { Did::PanelClosed }, at));
        }
        let full = all(&course);
        assert_eq!((full.len(), full[0].at, full[STEPS - 1].has), (STEPS, 20, Some(has(59))));
        // One heard of late takes the place of none that happened after it.
        let mut late = course.clone();
        late.push(step(5, Did::Summoned, 0));
        assert_eq!(all(&late), full);
        late.push(step(25, Did::Summoned, 0));
        let late = all(&late);
        assert!(late.len() == STEPS && late[0].at == 21 && late.iter().any(|s| s.did == Did::Summoned));
        // Nor is any taken for more of what was before or after something else, whichever is heard of first.
        let done = Did::Done { job: Job::Input, times: 1, ms: 5 };
        let steps = [(1, done), (2, Did::PanelClosed), (3, done), (4, done)];
        for order in [[1, 3, 0, 2], [0, 2, 3, 1], [3, 2, 1, 0]] {
            let mut late = Course::default();
            order.iter().for_each(|i| late.push(step(steps[*i].0, steps[*i].1, steps[*i].0)));
            assert_eq!(all(&late), [step(1, done, 1), step(2, Did::PanelClosed, 2), step(4, Did::Done { job: Job::Input, times: 2, ms: 5 }, 4)]);
        }
        // However often it is, it takes no more room, all of it is told with what was before, and it stays on its side of what comes
        // from another course.
        let mut often = Course::default();
        often.push(step(0, Did::Started, 1));
        often.push(step(1, Did::Done { job: Job::Input, times: 1, ms: 900 }, 1));
        for at in 2..10 * HELD as u64 {
            often.push(step(at, done, at));
        }
        assert_eq!(often.0.len(), HELD);
        let last = 10 * HELD as u64 - 1;
        // What is heard of late takes nothing of that away.
        often.push(step(0, Did::Woke, 1));
        assert!(matches!(all(&often)[..], [Step { did: Did::Started, .. }, Step { did: Did::Woke, .. }, Step { did: Did::Done { times, ms: 900, .. }, at, .. }] if u64::from(times) == last && at == last), "{:?}", all(&often));
        let mut other = Course::default();
        other.push(step(last - 50, Did::Summoned, 0));
        let both = often.with(&other);
        assert!(matches!(both[2..], [Step { did: Did::Done { .. }, has: Some(_), at: before, .. }, Step { did: Did::Summoned, .. }, Step { did: Did::Done { times: 50, .. }, .. }] if before == last - 50), "{both:?}");
        // Also where it is between two that were long ago.
        let mut often = Course::default();
        for at in 1..=HELD as u64 + 9 {
            often.push(Step { moment: Moment(moment(at).0, Turn { around: u64::from(at > 1), border: None }), ..step(at, done, at) });
        }
        let mut other = Course::default();
        other.push(Step { moment: Moment(moment(1).0, Turn { around: 1, border: None }), ..step(1, Did::Summoned, 0) });
        let both = often.with(&other);
        assert!(often.0.len() == HELD && matches!(both[..], [Step { did: Did::Done { times: 1, .. }, .. }, Step { did: Did::Summoned, .. }, Step { did: Did::Done { times, .. }, .. }] if times as usize == HELD + 8), "{both:?}");
        // A border is between those too, however full it is.
        let mut often = Course::default();
        for at in 1..HELD as u64 {
            often.push(step(at, if at % 2 == 0 { Did::PanelOpened } else { Did::PanelClosed }, 1));
        }
        let now = |ms| Step::new(1, None, Did::Done { job: Job::Input, times: 1, ms }, None);
        often.push(now(900));
        let then = Moment::border();
        std::thread::sleep(Duration::from_millis(1));
        often.push(now(1));
        often.push(now(2));
        assert!(matches!(often.since(then).with(&Course::default())[..], [Step { did: Did::Done { times: 2, ms: 2, .. }, .. }]), "{often:?}");
        // However soon they come one after the other, they stay in that order, in whosever course each is.
        let (mut its, mut other, mut before) = (Course::default(), Course::default(), Moment::now());
        for n in 0..1_000 {
            let now = Moment::now();
            assert!(now.0 > before.0);
            before = now;
            its.push(Step { moment: now, ..step(1, done, n) });
            other.push(Step { moment: Moment::around(), ..step(1, Did::Summoned, 0) });
        }
        let both = its.with(&other);
        assert!(both.len() == STEPS && both.chunks(2).all(|two| matches!(two, [Step { did: Did::Done { times: 1, .. }, .. }, Step { did: Did::Summoned, .. }])), "{both:?}");
        let (early, then, late) = (Moment::now(), Moment::border(), Moment::now());
        assert!(early.is_until(then) && !late.is_until(then));
        // What is read while a border comes is read again after it.
        let mut reads = 0;
        let (read, at) = Moment::of(|| {
            reads += 1;
            if reads == 1 {
                Moment::border();
            }
            (reads, Moment::now().1.border)
        });
        assert!(read.0 >= 2 && read.1 == at.1.border, "{read:?}");
        let turns = [Moment::now(), Moment::around(), Moment::now()].map(|m| m.1);
        assert!(turns[0].around < turns[1].around && turns[1].around <= turns[2].around, "{turns:?}");
        let mut other = Course::default();
        other.push(Step { has: None, ..step(65, Did::Woke, 0) });
        other.push(Step { has: None, ..step(1, Did::Summoned, 0) });
        let both = course.with(&other);
        assert_eq!((both.len(), both.iter().filter(|s| s.did == Did::Woke).count()), (STEPS, 1));
        assert!(both.is_sorted_by_key(|s| s.at) && both.iter().all(|s| s.did != Did::Summoned));
    }

    #[test]
    fn the_most_is_that_of_what_was_read_since() {
        let start = Instant::now();
        // Read so many seconds after the start, after that border.
        let at = |n, border: Option<u64>| Moment(Some(start + Duration::from_secs(n)), Turn { around: 0, border: border.map(|b| start + Duration::from_secs(b)) });
        let mut most = Most::default();
        assert_eq!(most.get(), None);
        most.read(401, at(1, None));
        assert_eq!(most.since(start + Duration::from_secs(2)).get(), None);
        for n in 1..=400 {
            most.read(401 - n, at(2 + n, Some(2)));
        }
        let end = start + Duration::from_secs(402);
        assert_eq!(most.get(), Some((401, end)));
        let most = most.since(start + Duration::from_secs(2));
        assert_eq!((most.get(), most.since(end).get()), (Some((400, end)), None));
        // Whichever is heard of first.
        let (two, three) = (start + Duration::from_secs(2), start + Duration::from_secs(3));
        let mut most = Most::default();
        most.read(5, at(3, Some(2)));
        most.read(9, at(1, None));
        assert_eq!((most.get(), most.since(two).get()), (Some((9, three)), Some((5, three))));
        // Also after the rest was forgotten, with something read since or not.
        for (mut most, left) in [(most.since(two), Some((5, three))), (Most::default().since(two), None)] {
            most.read(9, at(1, None));
            assert_eq!(most.get(), left);
        }
    }

    #[test]
    fn what_grows_each_time_is_a_clue_once_it_did_twice() {
        let mut g = Growth::default();
        for (n, mb) in [5, 10, 15, 20].into_iter().enumerate() {
            g.did(Over::Job(Job::Input), Some(mb * 2 * MB), Moment::default());
            g.did(Over::Panel, Some(mb * MB), Moment::default());
            let clue = g.clue();
            assert_eq!(clue.is_some(), n >= 2, "{n}");
        }
        assert_eq!(g.clue(), Some(Clue::Grows { what: Over::Panel, times: 3, each: 5 * MB }), "the panel's before what was done in it");
        g.did(Over::Panel, Some(20 * MB), Moment::default());
        assert_eq!(g.clue(), Some(Clue::Grows { what: Over::Job(Job::Input), times: 3, each: 10 * MB }), "not each time any more");
        g.did(Over::Job(Job::Input), Some(3 * MB), Moment::default());
        assert_eq!(g.clue(), None);
        for mb in [Some(30), None, Some(50), Some(60)] {
            g.did(Over::Window, mb.map(|mb| mb * MB), Moment::default());
        }
        assert_eq!(g.clue(), None, "only once since it could not be read");
        // What was done since a border is counted alone, also where nobody asked for that before more was done.
        let then = Instant::now();
        let (before, after) = (Moment::default(), Moment(Some(then), Turn { around: 1, border: Some(then) }));
        let mut g = Growth::default();
        for mb in [5, 10, 15, 20] {
            g.did(Over::Panel, Some(mb * MB), before);
        }
        assert_eq!(g.since(then).clue(), None);
        for mb in [22, 24] {
            g.did(Over::Panel, Some(mb * MB), after);
        }
        assert!(matches!(g.clue(), Some(Clue::Grows { times: 5, .. })));
        let mut g = g.since(then);
        assert_eq!(g.clue(), Some(Clue::Grows { what: Over::Panel, times: 2, each: 2 * MB }));
        g.did(Over::Panel, Some(26 * MB), after);
        assert!(matches!(g.clue(), Some(Clue::Grows { times: 3, .. })));
        // One from before that border, which is heard of late, is none of those: also once the rest was forgotten.
        for forgotten in [false, true] {
            let mut g = Growth::default();
            g.did(Over::Panel, Some(20 * MB), before);
            if forgotten {
                g = g.since(then);
            }
            for (mb, at) in [(22, after), (24, after), (20, before), (26, after)] {
                g.did(Over::Panel, Some(mb * MB), at);
            }
            assert_eq!(g.since(then).clue(), Some(Clue::Grows { what: Over::Panel, times: 3, each: 2 * MB }), "{forgotten}");
            assert!(!forgotten || g.clue() == g.since(then).clue());
            assert!(matches!(g.clue(), Some(Clue::Grows { times: 3, .. })), "it counts where it was: {g:?}");
        }
    }

    #[test]
    fn half_a_megabyte_is_nothing_left() {
        for (more, clue) in [(MB / 2, false), (MB / 2 + 1, true)] {
            let mut g = Growth::default();
            for n in 0..3 {
                g.did(Over::Panel, Some(5 * MB + n * more), Moment::default());
            }
            assert_eq!(g.clue().is_some(), clue, "{more}");
        }
    }

    /// Whatever is heard of first, and however many there were.
    #[test]
    fn what_grows_is_counted_in_the_order_it_was_done() {
        let grows = |times, each| Some(Clue::Grows { what: Over::Panel, times, each: each * MB });
        let start = moment(0).0.unwrap();
        let border = |at| Moment(moment(at).0, Turn { around: 1, border: Some(start) });
        for order in [[0, 1, 2, 3], [3, 2, 1, 0], [0, 2, 1, 3], [1, 3, 0, 2]] {
            let mut g = Growth::default();
            for n in order {
                g.did(Over::Panel, Some((10 + 2 * n) * MB), moment(n));
            }
            assert_eq!(g.clue(), grows(3, 2), "{order:?}");
            // One that could not be read parts those before it from those after it.
            g.did(Over::Panel, None, moment(1));
            assert_eq!(g.clue(), None, "{order:?}");
        }
        // Of one moment, and heard of the other way round: each is on its side of the border.
        let mut g = Growth::default();
        for (mb, at) in [(10, border(5)), (11, moment(5)), (11, border(6)), (12, border(7))] {
            g.did(Over::Panel, Some(mb * MB), at);
        }
        assert_eq!(g.since(start).clue(), grows(2, 1));
        // Those that are held no more still count, and only what is far too late does not.
        let many = 3 * BEHIND as u64;
        let mut g = Growth::default();
        for n in 1..=many {
            g.did(Over::Panel, Some(n * MB), border(n + 1));
        }
        assert_eq!((g.clue(), g.all[0].last.len()), (grows(many as u32 - 1, 1), BEHIND));
        g.did(Over::Panel, Some(900 * MB), moment(1));
        assert_eq!(g.clue(), grows(many as u32 - 1, 1));
        assert_eq!(g.since(start).clue(), g.clue(), "all of it was after that border");
        let later = moment(many + 2);
        assert_eq!(g.since(later.0.unwrap()).clue(), None, "and none after this one");
        // A border among those that are counted already: what came before it is what it is counted from.
        let mut g = Growth::default();
        for n in 1..=many {
            g.did(Over::Panel, Some(n * MB), if n <= 10 { moment(n) } else { border(n) });
        }
        assert_eq!((g.clue(), g.since(start).clue()), (grows(many as u32 - 1, 1), grows(many as u32 - 10, 1)));
    }

    /// Of two things in one second the one that came first stands first, whoever did them.
    #[test]
    fn things_of_one_second_keep_their_order() {
        let (mut own, mut around) = (Course::default(), Course::default());
        around.push(Step::new(5, None, Did::Summoned, None));
        let between = Instant::now();
        std::thread::sleep(Duration::from_millis(2));
        own.push(Step::new(5, None, Did::Quit, None));
        assert!(own.with(&around).iter().map(|s| s.did).eq([Did::Summoned, Did::Quit]));
        assert!(own.until(between).with(&around.until(between)).iter().map(|s| s.did).eq([Did::Summoned]));
    }

    #[test]
    fn records_of_one_kind_are_one_and_the_latest_counts() {
        let mut kept = Kept::default();
        kept.take(record(quit(101), 10), 10);
        kept.take(record(quit(101), 20), 20);
        assert_eq!((kept.records.len(), kept.records[0].times, kept.records[0].alike, kept.records[0].at), (1, 2, 2, 20));
        assert_eq!(kept.records[0].clue().as_deref(), Some("最近 2 次的退出代码都一样"));
        // The same once more, only newer: nothing is counted.
        kept.take(Record { event: kept.records[0].event.clone(), ..record(quit(101), 21) }, 21);
        assert_eq!((kept.records[0].times, kept.records[0].alike, kept.records[0].at), (2, 2, 21));
        // One that happened before, and was looked into for longer, is counted and takes nobody's place.
        kept.take(Record { app: "late".into(), ..record(quit(101), 15) }, 22);
        assert_eq!((kept.records[0].times, kept.records[0].alike, kept.records[0].at, kept.records[0].app.as_str()), (3, 3, 21, "0.22.0"));
        // One that was otherwise may have been between those.
        let mut between = kept.clone();
        between.take(record(quit(5), 15), 22);
        assert_eq!((between.records[0].times, between.records[0].alike, between.records[0].at), (4, 1, 21));
        between.take(record(quit(101), 16), 22);
        assert_eq!((between.records[0].times, between.records[0].alike), (5, 2));
        // One that was before all that were alike is not between them.
        let mut early = Kept::default();
        for (code, at) in [(101, 20), (101, 30), (5, 10), (101, 8), (101, 25)] {
            early.take(record(quit(code), at), 30);
        }
        assert_eq!((early.records[0].times, early.records[0].alike, early.records[0].at), (5, 3, 30));
        // Whatever is heard of first, they are in the order they happened, and what the file had is before them.
        for order in [[(5, 10), (101, 30), (101, 20)], [(101, 20), (5, 10), (101, 30)], [(101, 30), (101, 20), (5, 10)]] {
            let mut kept = Kept::default();
            order.into_iter().for_each(|(code, at)| kept.take(record(quit(code), at), 30));
            assert_eq!((kept.records[0].times, kept.records[0].alike), (3, 2), "{order:?}");
            kept.records.iter_mut().for_each(|r| (r.moment, r.ways) = Default::default());
            kept.take(record(quit(101), 40), 40);
            assert_eq!((kept.records[0].times, kept.records[0].alike), (4, 3));
            // However many there are, and where one that was otherwise is heard of after all of them.
            for n in 0..100 {
                kept.take(record(quit(101), 42 + n), 200);
            }
            assert_eq!(kept.records[0].alike, 103);
            kept.take(record(quit(5), 41), 200);
            assert_eq!((kept.records[0].times, kept.records[0].alike), (105, 100));
            // What is long ago takes no room, and is counted all the same.
            for n in 0..10 {
                kept.take(record(quit(101), 2_000 * (n + 1)), 99_999);
            }
            assert!(kept.records[0].alike == 110 && kept.records[0].ways.0.len() <= 2, "{:?}", kept.records[0].ways);
        }
        // One that is told of again is where the later of both is, whichever is heard of first.
        for order in [[0, 1, 2, 3], [1, 0, 2, 3], [2, 1, 3, 0], [0, 2, 3, 1]] {
            let once = record(quit(101), 10);
            let all = [once.clone(), Record { at: 21, moment: moment(21), ..once }, record(quit(5), 15), record(quit(5), 16)];
            let mut kept = Kept::default();
            order.iter().for_each(|i| kept.take(all[*i].clone(), 30));
            let [r] = &kept.records[..] else { panic!("{kept:?}") };
            assert_eq!((r.times, r.alike, r.at), (3, 1, 21), "{order:?}");
        }
        // The clock was set back since: what this run of the program saw later is later.
        let mut back = kept.clone();
        back.take(Record { moment: moment(23), ..record(quit(9), 4) }, 4);
        assert_eq!((back.records[0].trouble, back.records[0].at, back.records[0].times), (quit(9), 4, 4));
        // So it is once they come from the file, which has no more than the clock's time.
        back.take(Record { at: 2, moment: moment(24), ..record(Trouble::Hung { job: None, ms: 1 }, 2) }, 4);
        back.take(Record { at: 3, version: "1.1.0".into(), moment: moment(25), ..record(quit(9), 3) }, 4);
        back.records.iter_mut().for_each(|r| r.moment = Moment::default());
        let mut back = back.checked(4, |_| None);
        assert_eq!(back.records.iter().map(|r| r.at).collect::<Vec<_>>(), [3, 2, 4]);
        back.take(Record { at: 1, version: "1.2.0".into(), ..record(quit(9), 1) }, 4);
        assert_eq!(back.records.iter().map(|r| r.at).collect::<Vec<_>>(), [1, 3, 2, 4]);
        kept.take(record(quit(5), 30), 30);
        assert_eq!((kept.records[0].times, kept.records[0].alike, kept.records[0].clue()), (4, 1, None));
        // One told of again changes nothing of what came after it.
        let mut again = Kept::default();
        let first = record(quit(5), 1);
        for r in [first.clone(), record(quit(101), 2), record(quit(101), 3)] {
            again.take(r, 3);
        }
        let before = again.records.clone();
        again.take(first, 4);
        assert!(again.records == before && (before[0].times, before[0].alike) == (3, 2));
        kept.take(record(Trouble::Hung { job: Some(Job::Input), ms: 10_000 }, 40), 40);
        kept.take(Record { version: "1.1.0".into(), ..record(quit(5), 50) }, 50);
        kept.take(Record { part: Part::Main, ..record(quit(5), 60) }, 60);
        assert_eq!(kept.records.iter().map(|r| r.at).collect::<Vec<_>>(), [60, 50, 40, 30]);
        for n in 0..30 {
            kept.take(Record { version: format!("2.{n}.0"), ..record(quit(5), 100 + n) }, 100 + n);
        }
        assert_eq!((kept.records.len(), kept.records[KEPT - 1].at), (KEPT, 110));
        assert!(!kept.tidy(110 + KEPT_SECS) && kept.tidy(111 + KEPT_SECS));
        assert_eq!(kept.records.len(), KEPT - 1);
        // What is told of one that is still looked into comes before that, and it is one all the same.
        let mut kept = Kept::default();
        let first = record(Trouble::Memory { used: 30 * MB, limit: 10 * MB, since: 5 }, 10);
        kept.take(Record { at: 11, moment: moment(11), ..first.clone() }, 11);
        kept.take(first.clone(), 12);
        assert_eq!((kept.records.len(), kept.records[0].times, kept.records[0].at), (1, 1, 11));
        kept.take(Record { event: Event::new(), moment: moment(13), ..first.clone() }, 13);
        assert_eq!(kept.records[0].times, 2);
        for n in 0..300 {
            kept.take(Record { part: Part::Main, ..record(quit(1), 13 + n) }, 400);
        }
        assert!(kept.counted.len() <= 4, "those nobody can tell of again are forgotten: {}", kept.counted.len());
        kept.take(first, 400);
        assert_eq!(kept.records.iter().map(|r| r.times).collect::<Vec<_>>(), [300, 2], "the first once more, after all those");
        // One that had to go for others counts on, whatever is heard of first.
        for late in [false, true] {
            let mut kept = Kept::default();
            let of = |n: u64, at| Record { version: format!("1.{n}.0"), ..record(quit(101), at) };
            let mut all: Vec<Record> = (1..=20).map(|n| of(n, n)).chain([of(1, 21), of(21, 22)]).collect();
            if late {
                all.swap(20, 21);
            }
            all.into_iter().for_each(|r| kept.take(r, 22));
            assert_eq!(kept.records.iter().map(|r| r.at).collect::<Vec<_>>(), (3..=22).rev().collect::<Vec<_>>(), "{late}");
            assert_eq!((kept.records[1].times, kept.records[1].alike, kept.over.len()), (2, 2, 1), "{late}");
            assert!(kept.tidy(23 + KEPT_SECS) && kept.over.is_empty(), "nor is that kept for longer");
        }
        // Nothing but a newer one brings it back, also where another was deleted.
        for after in [false, true] {
            let mut kept = Kept::default();
            let all: Vec<Record> = (1..=21).map(|n| Record { version: format!("1.{n}.0"), ..record(quit(101), n) }).collect();
            all.iter().for_each(|r| kept.take(r.clone(), 22));
            let delete = |kept: &mut Kept| drop(kept.records.remove(0));
            if !after {
                delete(&mut kept);
            }
            kept.take(all[0].clone(), 22);
            kept.take(Record { event: Event::new(), at: 0, moment: moment(0), ..all[0].clone() }, 22);
            if after {
                delete(&mut kept);
            }
            assert_eq!((kept.records.len(), kept.over.len(), kept.over[0].times, kept.over[0].at), (KEPT - 1, 1, 2, 1), "{after}");
            kept.take(Record { event: Event::new(), at: 22, moment: moment(22), ..all[0].clone() }, 22);
            assert_eq!((kept.records.len(), kept.records[0].times, kept.over.len()), (KEPT, 3, 0), "{after}");
        }
        // One that is too old to be there is not counted on.
        let mut kept = Kept::default();
        kept.take(record(quit(101), 10), 10);
        kept.take(record(quit(101), 11 + KEPT_SECS), 11 + KEPT_SECS);
        kept.take(record(quit(101), 9), 11 + KEPT_SECS);
        assert_eq!((kept.records.len(), kept.records[0].times, kept.records[0].alike), (1, 1, 1));
    }

    /// K-496.
    #[test]
    fn the_most_at_rest_is_kept_of_this_version_and_the_one_before() {
        let mut kept = Kept::default();
        assert!(kept.rested("echo", "1.0.0", 5 * MB, moment(1)) && !kept.rested("echo", "1.0.0", 3 * MB, moment(1)) && !kept.rested("echo", "1.0.0", 5 * MB, moment(1)));
        assert_eq!(kept.both("echo", "1.0.0", moment(99)), []);
        assert!(kept.rested("echo", "2.0.0", 30 * MB, moment(2)));
        let high = |v: &str, mb: u64| High { version: v.into(), claimed: mb * MB, moment: Moment::default(), seen: Seen::default() };
        assert_eq!(kept.both("echo", "2.0.0", moment(99)), [high("1.0.0", 5), high("2.0.0", 30)]);
        assert_eq!(kept.both("echo", "3.0.0", moment(99)), [], "nothing is known of this one yet");
        assert!(kept.rested("echo", "1.0.0", 2 * MB, moment(3)), "gone back");
        assert_eq!(kept.both("echo", "1.0.0", moment(99)), [high("2.0.0", 30), high("1.0.0", 5)]);
        assert!(kept.rested("echo", "3.0.0", 7 * MB, moment(5)));
        assert_eq!(kept.both("echo", "3.0.0", moment(99)), [high("1.0.0", 5), high("3.0.0", 7)]);
        // What is heard of late stands where it was: 2.5.0 was between those, and 2.0.0 before them.
        assert!(kept.rested("echo", "1.0.0", 6 * MB, moment(3)) && !kept.rested("echo", "2.0.0", 90 * MB, moment(2)));
        assert_eq!(kept.both("echo", "3.0.0", moment(99)), [high("1.0.0", 6), high("3.0.0", 7)]);
        assert!(kept.rested("echo", "2.5.0", 9 * MB, moment(4)));
        assert_eq!(kept.both("echo", "3.0.0", moment(99)), [high("2.5.0", 9), high("3.0.0", 7)]);
        // So do those of the file, before any seen since.
        let file = kept.last_two()["echo"].iter().map(|h| High { moment: Moment::default(), ..(*h).clone() }).collect();
        kept.highs.insert("echo".into(), file);
        assert!(kept.rested("echo", "2.5.0", MB, moment(6)));
        assert_eq!(kept.both("echo", "2.5.0", moment(99)), [high("3.0.0", 7), high("2.5.0", 9)]);
        assert_eq!(kept.both("other", "1.0.0", moment(99)), []);
        // What is told of late says what was known then: also where it was seen since, with less or with more.
        let mut kept = Kept::default();
        for (version, mb, at) in [("1.0.0", 5, 1), ("2.0.0", 30, 2), ("2.0.0", 20, 4), ("2.0.0", 80, 5), ("1.0.0", 9, 6)] {
            kept.rested("echo", version, mb * MB, moment(at));
        }
        assert_eq!(kept.both("echo", "2.0.0", moment(1)), []);
        assert_eq!(kept.both("echo", "2.0.0", moment(3)), [high("1.0.0", 5), high("2.0.0", 30)]);
        assert_eq!(kept.both("echo", "2.0.0", moment(5)), [high("1.0.0", 5), high("2.0.0", 80)]);
        assert_eq!(kept.both("echo", "1.0.0", moment(6)), [high("2.0.0", 80), high("1.0.0", 9)]);
        // The version before is the same one, with the same, whatever is heard of first.
        for order in [[0, 1, 2, 3], [0, 1, 3, 2], [3, 1, 2, 0]] {
            let mut kept = Kept::default();
            for (version, mb, at) in order.map(|i| [("a", 50, 1), ("b", 5, 2), ("a", 20, 3), ("c", 30, 4)][i]) {
                kept.rested("echo", version, mb * MB, moment(at));
            }
            assert_eq!(kept.both("echo", "c", moment(9)), [high("a", 50), high("c", 30)], "{order:?}");
            assert_eq!(kept.last_two()["echo"], [&high("a", 50), &high("c", 30)]);
            // Where many were there since, and longer ago than anything is heard of late.
            for n in 0..20 {
                kept.rested("echo", &format!("{n}"), MB, moment(11 + n));
            }
            kept.rested("echo", "a", 20 * MB, moment(10));
            assert_eq!(kept.both("echo", "0", moment(11))[0], high("a", 50));
            kept.rested("echo", "d", MB, moment(1_000));
            assert_eq!(kept.last_two()["echo"], [&high("19", 1), &high("d", 1)]);
        }
        // One that is heard of late is known for what came after it.
        kept.rested("echo", "2.0.0", 50 * MB, moment(3));
        assert_eq!(kept.both("echo", "2.0.0", moment(4)), [high("1.0.0", 5), high("2.0.0", 50)]);
        assert_eq!(kept.both("echo", "2.0.0", moment(2)), [high("1.0.0", 5), high("2.0.0", 30)]);
        // What is long ago is one, and what the file had was there before all.
        kept.highs.values_mut().flatten().for_each(|h| (h.moment, h.seen) = Default::default());
        assert_eq!(kept.both("echo", "2.0.0", moment(1)), [high("1.0.0", 9), high("2.0.0", 80)]);
        for n in 1..=100 {
            kept.rested("echo", "2.0.0", (80 + n) * MB, moment(20 * n));
        }
        assert_eq!(kept.both("echo", "2.0.0", moment(2_000)), [high("1.0.0", 9), high("2.0.0", 180)]);
        assert_eq!(kept.both("echo", "2.0.0", moment(1_500)), [high("1.0.0", 9), high("2.0.0", 155)]);
        assert!(kept.highs["echo"].iter().all(|h| h.seen.all.len() <= 31));
        assert_eq!(compared(&high("0.6.0", 12), &high("0.7.0", 86)), "休息时申请的内存：0.6.0 最高 12 MB，0.7.0 最高 86 MB");
    }

    /// A record says what there was until then, whatever is heard of first.
    #[test]
    fn what_is_heard_of_late_is_as_if_it_came_in_time() {
        let high = |v: &str, mb: u64| High { version: v.into(), claimed: mb * MB, moment: Moment::default(), seen: Seen::default() };
        // When a version was there last counts, and not when it had most.
        let mut kept = Kept::default();
        for (version, mb, at) in [("a", 50, 1), ("b", 5, 2), ("a", 20, 3), ("c", 30, 4), ("a", 20, 5)] {
            kept.rested("echo", version, mb * MB, moment(at));
        }
        assert_eq!(kept.both("echo", "c", moment(4)), [high("a", 50), high("c", 30)]);
        // One that was there long before is still the version before for what is heard of late.
        let mut kept = Kept::default();
        for (version, mb, at) in [("a", 5, 1), ("b", 30, 700), ("c", 9, 701)] {
            kept.rested("echo", version, mb * MB, moment(at));
        }
        assert_eq!(kept.both("echo", "b", moment(700)), [high("a", 5), high("b", 30)]);
        // One the person went back to is what it was, however long ago that was and whatever is heard of first.
        for order in [[0, 1, 2, 3, 4], [0, 1, 2, 4, 3]] {
            let mut kept = Kept::default();
            for (version, mb, at) in order.map(|i| [("a", 50, 1), ("b", 5, 100), ("c", 5, 200), ("a", 20, 900), ("d", 30, 1_000)][i]) {
                kept.rested("echo", version, mb * MB, moment(at));
            }
            assert_eq!(kept.both("echo", "d", moment(1_000)), [high("a", 50), high("d", 30)], "{order:?}");
        }
        // However much was read in that time, what there was at its beginning is known.
        let mut kept = Kept::default();
        kept.rested("echo", "a", 5 * MB, moment(1));
        for n in 0..1_500 {
            kept.rested("echo", "b", (30 + n) * MB, (moment(2).0.unwrap() + Duration::from_millis(300 * n)).into());
        }
        assert_eq!(kept.both("echo", "b", moment(2)), [high("a", 5), high("b", 30)]);
        // Of two that were in the file the one that was seen last is before, also where the other is there again by now.
        let mut kept = Kept { highs: BTreeMap::from([("echo".to_string(), vec![high("a", 5), high("b", 6)])]), ..Kept::default() };
        kept.rested("echo", "c", 7 * MB, moment(1));
        kept.rested("echo", "a", 8 * MB, moment(2));
        assert_eq!(kept.both("echo", "c", moment(1)), [high("b", 6), high("c", 7)]);
        assert_eq!(kept.last_two()["echo"], [&high("c", 7), &high("a", 8)]);
        // A record is there before what was read until then is heard of: it says the same.
        let mut kept = Kept::default();
        kept.rested("echo", "1.0.0", 30 * MB, moment(3));
        kept.take(record(quit(1), 4), 9);
        assert!(!kept.rested("echo", "1.0.0", 30 * MB, moment(9)) && kept.records[0].highs.is_empty());
        assert!(kept.rested("echo", "0.9.0", 5 * MB, moment(2)));
        assert_eq!(kept.records[0].highs, [high("0.9.0", 5), high("1.0.0", 30)]);
        // It is told of again, as it was then: what was heard since stays, whichever of the two says more otherwise.
        for (before, again) in [(None, None), (Some(Made::default()), None), (None, Some(Made::default()))] {
            let mut kept = Kept::default();
            let told = record(quit(1), 4);
            kept.take(Record { made: before.clone(), ..told.clone() }, 9);
            kept.rested("echo", "0.9.0", 5 * MB, moment(2));
            kept.rested("echo", "1.0.0", 30 * MB, moment(3));
            kept.take(Record { made: again.clone(), ..told }, 9);
            let [r] = &kept.records[..] else { panic!("{:?}", kept.records) };
            assert_eq!((&r.highs[..], r.made.is_some(), r.times), (&[high("0.9.0", 5), high("1.0.0", 30)][..], before.is_some() || again.is_some(), 1));
        }
        kept.rested("echo", "1.0.0", 80 * MB, moment(8));
        assert_eq!(kept.records[0].highs, [high("0.9.0", 5), high("1.0.0", 30)]);
    }

    /// K-492 and K-495: what is written says all there is, and no name but those that may stand there.
    #[test]
    fn a_record_reads_whole_in_both_languages() {
        let made = Made { large: 80 * MB, small: 4 * MB, code: MB, other: MB, largest: vec![5 * MB, 4 * MB], threads: 4, handles: 308, objects: 2 };
        let r = Record {
            clue: Some(Clue::Grows { what: Over::Panel, times: 16, each: 47 * MB / 10 }),
            highs: vec![High { version: "0.9.0".into(), claimed: 5 * MB, moment: Moment::default(), seen: Seen::default() }, High { version: "1.0.0".into(), claimed: 86 * MB, moment: Moment::default(), seen: Seen::default() }],
            first: Some(Made { large: 5 * MB, threads: 3, ..made.clone() }),
            made: Some(made),
            processes: vec![Process::new("ECHO.exe", Some("echo.exe"), 86 * MB, 71 * MB), Process::new("secret-文件.exe", Some("echo.exe"), MB, MB)],
            course: vec![
                Step { who: Some(Who::Other), ..step(900, Did::Started, 1) },
                Step { who: Some(Who::Listed(Name { zh: "音乐".into(), en: "Music".into() })), has: None, ..step(930, Did::Quit, 1) },
                Step { has: Some(Has { claimed: 86 * MB, used: 71 * MB }), ..step(990, Did::PanelClosed, 0) },
            ],
            ..record(Trouble::Memory { used: 71 * MB, limit: 10 * MB, since: 400 }, 1000)
        };
        let text = r.text(1000);
        assert_eq!(
            text,
            "FinalTools 异常记录\n扩展「回声」1.0.0\nFinalTools 0.22.0 · Windows 10.0.26300.1 · 内存 32 GB\n一共 1 次，最近一次：刚刚\n\n\
【问题】\n实际占用 71 MB，上限 10 MB\n10 分钟前开始超过上限的两倍\n\n\
【线索】\n每次打开再关闭面板，多留约 4.7 MB，16 次都这样\n\n\
【和上一版比较】\n休息时申请的内存：0.9.0 最高 5 MB，1.0.0 最高 86 MB\n\n\
【申请的内存由什么组成，刚启动 → 出问题时】\n1 MB 以上的大块：5 MB → 80 MB\n小块：4 MB → 4 MB\n程序文件：1 MB → 1 MB\n其他：1 MB → 1 MB\n最大的几块：5 MB、4 MB\n\n\
【资源，刚启动 → 出问题时】\n线程：3 → 4\n句柄：308 → 308\n窗口与图形对象：2 → 2\n\n\
【进程】\necho.exe：申请 86 MB，实际占用 71 MB\n其他程序：申请 1 MB，实际占用 1 MB\n\n\
【经过，最近的在前】\n10 秒前：关闭面板，之后实际占用 71 MB，申请 86 MB\n1 分钟前：「音乐」意外退出\n1 分钟前：一个扩展：启动，之后实际占用 1 MB，申请 1 MB\n"
        );
        with(Lang::En, || {
            let text = r.text(1000 + 3600);
            assert!(text.contains("Extension “Echo” 1.0.0") && text.contains("“Music”: Quit unexpectedly") && text.contains("Another program: 1 MB reserved"), "{text}");
            assert!(text.chars().all(|c| c.is_ascii() || "“”→·".contains(c)), "{text}");
        });
        let bare = record(Trouble::Quit { code: Some(0xC000_0005), ran: 7_300, row: 1, sent: false }, 1000).text(1000);
        assert!(bare.contains("意外退出，退出代码 0xC0000005\n这次运行了 2 小时 1 分钟\n") && bare.contains("【进程】\n没有\n") && bare.contains("【申请的内存由什么组成】\n没有\n"), "{bare}");
        assert!(bare.contains("【出错处与调用经过】\n没有，这个扩展没有给出\n"), "{bare}");
        // It ended, and was looked into as it started only.
        let ended = Record { first: r.first.clone(), ..record(quit(7), 1000) };
        let text = ended.text(1000);
        assert!(text.contains("【申请的内存由什么组成，只有刚启动时的】\n1 MB 以上的大块：5 MB\n") && text.contains("最大的几块：5 MB、4 MB\n"), "{text}");
        assert!(text.contains("【资源，只有刚启动时的】\n线程：3\n句柄：308\n"), "{text}");
        assert!(with(Lang::En, || ended.text(1000)).contains("[Resources, only as it had just started]\nThreads: 3\n"));
        let files = Record { part: Part::Files, ..record(Trouble::NotStarted { code: None, row: 1 }, 1000) }.text(1000);
        assert!(!files.contains("扩展") && !files.contains("出错处"), "{files}");
    }

    #[test]
    fn what_this_program_never_wrote_is_not_read() {
        let good = Kept { records: vec![record(quit(1), 5)], highs: BTreeMap::from([("echo".to_string(), vec![High { version: "1.0.0".into(), claimed: 1, moment: Moment::default(), seen: Seen::default() }])]), ..Kept::default() };
        assert_eq!(good.clone().checked(5, |_| None), good);
        let text = |r: Record| Kept { records: vec![r], ..Kept::default() }.checked(5, |_| None).records.len();
        let highs = |n| vec![High { version: "1.0.0".into(), claimed: 1, moment: Moment::default(), seen: Seen::default() }; n];
        assert_eq!([2, 3].map(|n| text(Record { highs: highs(n), ..record(quit(1), 5) })), [1, 0]);
        let twice = Kept { highs: BTreeMap::from([("echo".to_string(), highs(2)), ("other".to_string(), highs(1))]), ..Kept::default() };
        assert!(twice.checked(5, |_| None).highs.keys().eq(["other"]), "nobody knows which of them it is");
        let mut none = Kept { highs: (0..PLUGINS).map(|n| (format!("p{n}"), Vec::new())).collect(), ..Kept::default() }.checked(5, |_| None);
        assert!(none.highs.is_empty() && none.rested("echo", "1.0.0", MB, moment(1)), "they take no place");
        let many = Kept { highs: (0..2 * PLUGINS).map(|n| (format!("p{n}"), highs(1))).collect(), ..Kept::default() };
        let mut many = many.checked(5, |_| None);
        assert_eq!(many.highs.len(), PLUGINS);
        // One more is not taken, and the next start has all that are there.
        assert!(!many.rested("zz", "1.0.0", MB, moment(1)) && many.rested("p0", "1.0.0", MB, moment(1)));
        assert_eq!(many.clone().checked(5, |_| None).highs, many.highs);
        // Of the names of processes only those that may be told are taken from it.
        let named = |part, names: &[&str]| {
            let processes = names.iter().map(|n| Process { name: Some(n.to_string()), own: *n == "my.txt", claimed: MB, used: MB }).collect();
            let kept = Kept { records: vec![Record { part, processes, ..record(quit(1), 5) }], ..Kept::default() }.checked(5, |id| (id == "echo").then(|| "echo.exe".to_string()));
            kept.records[0].processes.iter().map(|p| p.told().to_string()).collect::<Vec<_>>()
        };
        let names = ["C:\\Users\\me\\echo.exe", "other.exe", "my.txt", "echo.exe", "ECHO.exe", "FinalTools.exe"];
        let others = ["其他程序"; 5];
        assert_eq!(named(Part::Plugin("echo".into()), &names), ["其他程序", "其他程序", "它自己的程序", "echo.exe", "echo.exe", "finaltools.exe"]);
        assert_eq!(named(Part::Plugin("gone".into()), &names)[..], [&others[..2], &["它自己的程序"], &others[..2], &["finaltools.exe"]].concat());
        assert_eq!(named(Part::Main, &names)[..], [&others[..], &["finaltools.exe"]].concat());
        for end in ['\n', '\r', '\u{85}', '\u{2028}', '\u{2029}'] {
            assert_eq!(text(Record { name: Name { zh: format!("a{end}【问题】"), en: "a".into() }, ..record(quit(1), 5) }), 0);
            assert_eq!(text(Record { version: format!("1{end}"), ..record(quit(1), 5) }), 0);
        }
        assert_eq!(text(Record { version: "1".repeat(65), ..record(quit(1), 5) }), 0);
        // It was not so more often in a row than it was at all.
        assert_eq!([(1, 2), (2, 2), (2, 0), (0, 0)].map(|(times, alike)| text(Record { times, alike, ..record(quit(1), 5) })), [0, 1, 0, 0]);
        // Of several that are one and the same only the first is taken, so that it can be deleted.
        let twice = Kept { records: vec![Record { times: 3, ..record(quit(1), 5) }, record(quit(2), 4), record(Trouble::NoFolder, 3)], ..Kept::default() }.checked(5, |_| None);
        assert_eq!(twice.records.iter().map(|r| (r.times, r.at)).collect::<Vec<_>>(), [(3, 5), (1, 3)]);
        assert_eq!(text(Record { course: vec![step(1, Did::Woke, 1); STEPS + 1], ..record(quit(1), 5) }), 0);
    }

    #[test]
    fn numbers_read_as_people_say_them() {
        assert_eq!([0, MB / 19, 99 * MB, 100 * MB, 1234 * MB].map(bytes), ["0 MB", "0.1 MB", "99 MB", "100 MB", "1,234 MB"]);
        assert_eq!(bytes(u64::MAX), "17,592,186,044,416 MB", "a file may say so");
        for t in [Trouble::Quit { code: None, ran: u64::MAX, row: 1, sent: false }, Trouble::Quit { code: None, ran: u64::MAX, row: 1, sent: true }, Trouble::Processor { share: 1, over: u64::MAX, since: 0 }] {
            assert!(record(t, 0).text(0).contains("小时"), "{t:?}");
        }
        let mut kept = Kept { highs: BTreeMap::from([("echo".to_string(), vec![High { version: "1.0.0".into(), claimed: u64::MAX, moment: Moment::default(), seen: Seen::default() }])]), ..Kept::default() };
        assert!(!kept.rested("echo", "1.0.0", MB, Moment::now()));
        assert_eq!([0, 7, 801].map(percent), ["0.0%", "0.7%", "80.1%"]);
        assert_eq!([0, 5, 60, 7200, 90_000].map(|s| ago(100_000, 100_000 - s)), ["刚刚", "5 秒前", "1 分钟前", "2 小时前", "1 天前"]);
        assert_eq!(ago(5, 9), "刚刚", "the clock was set back");
    }
}
