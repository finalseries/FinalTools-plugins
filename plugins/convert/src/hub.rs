//! The part that stays: hears the ring, the panel and the work, one after another on a thread of its own.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{channel, Receiver, Sender};

use convert_core::{offers, Spoken, To};
use drag_ring::{Hears, Next, Part, Ring, Say};
use file_menu::Menu;
use ft_plugin_guest::core::settings::{Page, Value};
use ft_plugin_guest::core::ui::{Event, Tree};
use ft_plugin_guest::Remote;
use lang::{tr, trf, Lang, Text};
use ring_link::{Offer, Provides, Served, CONVERT};

use crate::ask::{self, Ask, Asking};
use crate::panel::{self, Look};
use crate::settings::{Settings, Store};
use crate::work::{self, Done, News, Running};

pub enum Word {
    /// Answered when the panel has something on it.
    Open(Remote, Sender<()>),
    Event(Event),
    Close,
    Dark(bool),
    /// It is another one: what is there is said again.
    Language,
    Page(Sender<Page>),
    Set(String, Value, Sender<Result<(), String>>),
    /// Dropped on the ring.
    Chosen(Vec<PathBuf>, u8),
    /// Dropped on the ring of 快捷圆环, with its middle there.
    Taken(Vec<PathBuf>, u8, (i32, i32)),
    /// Chosen in File Explorer's menu.
    Menu(Vec<PathBuf>, u8),
    /// What the person answered to the question of this number, if anything.
    Asked(u64, Option<To>),
    /// The person wants to see what the ring said is done.
    Clicked,
    /// Of the piece of work of this number; None when it ended.
    Worked(u64, Option<News>),
    /// Everything is to end.
    End(Sender<()>),
}

/// The words are taken until [`Word::End`].
pub fn start(data: PathBuf) -> Sender<Word> {
    let (words, heard) = channel();
    let to = words.clone();
    std::thread::spawn(move || {
        let mut hub = Hub::new(&data, to.clone());
        // Without it this has its own ring, as if there was no other.
        hub.served = ring_link::serve(CONVERT, Asked(to)).ok();
        hub.apply();
        hub.run(&heard);
    });
    words
}

/// Files that become something, all at once.
pub struct Job {
    number: u64,
    pub to: To,
    pub files: Vec<PathBuf>,
    /// Of each file. Of one PDF of all there is one, at the first or at the one it failed at.
    pub results: Vec<Option<Result<PathBuf, Spoken>>>,
    /// How much of each is done, where that is known.
    pub parts: Vec<f32>,
    /// How much of FFmpeg is there, while it is fetched.
    pub fetched: Option<f32>,
    /// It cannot be done without FFmpeg, which is not here.
    lacks: bool,
    /// How many bytes those had that were made smaller, and have now.
    sizes: (u64, u64),
    ended: bool,
    pub cancelled: bool,
}

impl Job {
    pub fn is_going(&self) -> bool {
        !self.ended
    }

    pub fn failed(&self) -> usize {
        let results = self.results.iter().flatten();
        results.filter(|r| r.is_err()).count()
    }

    pub fn part(&self) -> f32 {
        if let Some(fetched) = self.fetched {
            return fetched;
        }
        let each = self.results.iter().zip(&self.parts);
        let done: f32 = each.map(|(r, p)| if r.is_some() { 1.0 } else { *p }).sum();
        done / self.files.len().max(1) as f32
    }

    /// By so many hundredths they are smaller now, if that was wanted.
    pub fn saved(&self) -> Option<u64> {
        let (had, has) = self.sizes;
        (had > has).then(|| 100 - (has * 100).div_ceil(had))
    }

    /// Whether there was nothing to do for any of them.
    pub fn is_as_small(&self) -> bool {
        let is_same =
            |(file, r): (&PathBuf, &Option<_>)| matches!(r, Some(Ok(made)) if made == file);
        self.files.iter().zip(&self.results).all(is_same)
    }

    pub fn says(&self) -> String {
        if self.ended {
            return panel::finished(self);
        }
        let percent = match (self.part() * 100.0) as u32 {
            0 => String::new(),
            n => format!(" {n}%"),
        };
        if self.fetched.is_some() {
            return trf!("正在下载 FFmpeg{percent}", "Downloading FFmpeg{percent}");
        }
        let done = self.results.iter().flatten().count();
        match self.files.len() {
            1 => format!("{}{percent}", work::doing(self.to)),
            all if self.to == To::OnePdf => {
                trf!(
                    "正在把 {all} 个文件合成一个 PDF",
                    "Combining {all} files into one PDF"
                )
            }
            all if work::is_other(self.to) => {
                trf!("正在转换 {done} / {all}", "Converting {done} of {all}")
            }
            all => trf!(
                "{} {done} / {all}",
                "{}, {done} of {all}",
                work::doing(self.to)
            ),
        }
    }

    /// For the same reason all of it that nothing was heard of. Of one PDF of all there is one result.
    fn fails(&mut self, why: &Spoken) {
        let is_one = self.to == To::OnePdf;
        for n in 0..self.results.len() {
            if is_one && self.results.iter().any(Option::is_some) {
                return;
            }
            self.results[n].get_or_insert_with(|| Err(why.clone()));
        }
    }

    /// The same where the ring was, where there is less room.
    fn on_ring(&self) -> Say {
        let all = self.files.len();
        if !self.ended {
            let what = if self.fetched.is_some() {
                tr!("下载 FFmpeg", "Getting FFmpeg").into()
            } else {
                work::briefly_doing(self.to)
            };
            // Of one there is nothing to count.
            let is_one = all == 1 || self.to == To::OnePdf || self.fetched.is_some();
            let done = self.results.iter().flatten().count();
            let count = (!is_one).then_some((done, all));
            let part = self.part();
            return Say::Going { count, part, what };
        }
        let failed = self.failed();
        if failed == 0 && self.is_as_small() {
            return Say::Done {
                what: tr!("已经够小了", "Small enough").into(),
                then: tr!("没有另存", "No copy saved").into(),
            };
        }
        if let (0, Some(percent)) = (failed, self.saved()) {
            return Say::Done {
                what: trf!("小了 {percent}%", "{percent}% smaller"),
                then: tr!("打开文件夹", "Open folder").into(),
            };
        }
        if failed == 0 {
            return Say::Done {
                what: match self.cancelled {
                    true => self.says(),
                    false => work::briefly_did(self.to),
                },
                then: tr!("打开文件夹", "Open folder").into(),
            };
        }
        let mut why = self
            .results
            .iter()
            .flatten()
            .filter_map(|r| r.as_ref().err());
        let not = match work::is_other(self.to) {
            true => tr!("没转成", "not converted"),
            false => tr!("没做成", "not finished"),
        };
        let (what, then) = match (why.next(), self.made()) {
            (Some(why), None) if failed == 1 || self.cancelled => work::briefly(why),
            _ => (
                trf!("{failed} 个{not}", "{failed} {not}"),
                tr!("打开面板查看", "See the panel").into(),
            ),
        };
        Say::Failed { what, then }
    }

    /// What was made first, rather than what there was already.
    fn made(&self) -> Option<&Path> {
        let results = || {
            self.results
                .iter()
                .flatten()
                .filter_map(|r| r.as_ref().ok())
        };
        let new = results().find(|made| !self.files.contains(made));
        new.or_else(|| results().next()).map(PathBuf::as_path)
    }
}

struct Hub {
    words: Sender<Word>,
    /// Where FFmpeg goes, and whether the person said that it may.
    folder: PathBuf,
    may_fetch: bool,
    /// What waits for that.
    asks: Vec<Job>,
    store: Store,
    ring: Option<Ring>,
    /// Whether that opens for what is dragged, or only says something.
    rings: bool,
    /// And the language it is in.
    menu: Option<(Menu, Lang)>,
    /// What was asked last, if it is not answered: its number, and the files it is about.
    question: Option<(u64, Vec<PathBuf>, Asking)>,
    questions: u64,
    /// 快捷圆环 can ask and hand over files.
    served: Option<Served>,
    dark: bool,
    panel: Option<Remote>,
    drawn: Option<Tree>,
    picked: Vec<PathBuf>,
    trouble: Option<Spoken>,
    /// The last one, going or done.
    job: Option<Job>,
    running: Option<Running>,
    waiting: VecDeque<Job>,
    /// The number of what was dropped on the ring last: only of that anything is said there. And what became of it.
    on_ring: Option<u64>,
    ring_made: Option<PathBuf>,
    /// Counts them.
    jobs: u64,
}

/// The ring's thread only asks for what names say, and leaves the rest to the hub.
struct Ear {
    words: Sender<Word>,
    /// 快捷圆环 can ask here.
    is_served: bool,
}

fn parts(files: &[PathBuf]) -> Vec<Part> {
    let part = |to: To| {
        let (name, note, way) = work::on_ring(to, files)?;
        Some(Part {
            id: work::number(to),
            name: name.into(),
            note: note.into(),
            way,
            icon: None,
        })
    };
    offers(files).into_iter().filter_map(part).collect()
}

impl Hears for Ear {
    /// There is one ring at a time.
    fn listens(&self) -> bool {
        !(self.is_served && ring_link::is_here())
    }

    fn offers(&self, files: &[PathBuf]) -> Vec<Part> {
        parts(files)
    }

    fn chosen(&self, files: Vec<PathBuf>, id: u8, _: (i32, i32)) -> Next {
        let _ = self.words.send(Word::Chosen(files, id));
        Next::Here
    }

    fn clicked(&self) {
        let _ = self.words.send(Word::Clicked);
    }
}

/// The same for the ring of 快捷圆环.
struct Asked(Sender<Word>);

impl Provides for Asked {
    fn offers(&self, files: &[PathBuf]) -> Vec<Offer> {
        let offer = |p: Part| Offer {
            id: p.id,
            name: p.name,
            note: p.note,
            way: p.way,
        };
        parts(files).into_iter().map(offer).collect()
    }

    fn takes(&self, files: Vec<PathBuf>, id: u8, at: (i32, i32)) -> bool {
        // Only what was offered.
        parts(&files).iter().any(|p| p.id == id) && self.0.send(Word::Taken(files, id, at)).is_ok()
    }
}

impl Hub {
    fn new(data: &Path, words: Sender<Word>) -> Hub {
        Hub {
            words,
            folder: data.join("ffmpeg"),
            may_fetch: false,
            asks: Vec::new(),
            store: Store::open(data),
            ring: None,
            rings: false,
            menu: None,
            question: None,
            questions: 0,
            served: None,
            dark: false,
            panel: None,
            drawn: None,
            picked: Vec::new(),
            trouble: None,
            job: None,
            running: None,
            waiting: VecDeque::new(),
            on_ring: None,
            ring_made: None,
            jobs: 0,
        }
    }

    fn run(mut self, heard: &Receiver<Word>) {
        while let Ok(word) = heard.recv() {
            if let Word::End(done) = word {
                self.end(heard);
                let _ = done.send(());
                return;
            }
            self.hear(word);
            self.draw();
        }
    }

    /// The work hears that it is over, and is waited for: it takes away what is not finished.
    fn end(&mut self, heard: &Receiver<Word>) {
        self.served = None;
        (self.ring, self.menu, self.question) = (None, None, None);
        self.waiting.clear();
        let Some(number) = self.running.take().and(self.job.as_ref()).map(|j| j.number) else {
            return;
        };
        while let Ok(word) = heard.recv_timeout(crate::LAST) {
            if matches!(word, Word::Worked(n, None) if n == number) {
                return;
            }
        }
    }

    fn hear(&mut self, word: Word) {
        match word {
            Word::Open(remote, done) => {
                (self.panel, self.drawn) = (Some(remote), None);
                self.draw();
                let _ = done.send(());
            }
            Word::Close => {
                self.panel = None;
                self.picked.clear();
                // What the ring asks may still be answered there.
                let on_ring = self.on_ring;
                self.asks.retain(|j| Some(j.number) == on_ring);
                // What is done was seen.
                self.job.take_if(|j| j.ended);
            }
            Word::Event(event) => self.event(event),
            Word::Dark(dark) => {
                self.dark = dark;
                if let Some(ring) = &self.ring {
                    ring.dark(dark);
                }
                if let Some((_, _, asking)) = &mut self.question {
                    asking.dark(dark);
                }
            }
            Word::Language => {
                if let Some((_, _, asking)) = &mut self.question {
                    asking.language();
                }
                // File Explorer has the words of the menu as they were handed over.
                if self.menu.take_if(|m| m.1 != lang::current()).is_some() {
                    self.start_menu();
                }
                if let (Some(ring), Some(say)) = (&self.ring, self.holds()) {
                    ring.say(say);
                }
            }
            Word::Page(answer) => {
                let _ = answer.send(panel::page(self.store.now, self.is_elsewhere()));
            }
            Word::Set(id, value, answer) => {
                let set = value.on().map_or(Ok(()), |on| self.set(&id, on));
                let set = set.map_err(|why| why.to_string());
                let _ = answer.send(set);
            }
            Word::Chosen(files, number) => {
                if let Some(to) = work::numbered(number) {
                    self.add(files, to, true);
                }
            }
            Word::Taken(files, number, at) => {
                if let Some(to) = work::numbered(number) {
                    if let Some(ring) = &self.ring {
                        ring.takes(parts(&files), files.len(), number, at);
                    }
                    self.add(files, to, true);
                }
            }
            Word::Menu(files, number) => {
                if let Some(ask) = Ask::numbered(number) {
                    return self.ask(ask, files);
                }
                self.comes();
                match work::numbered(number) {
                    // Explorer cannot be told to leave it out for one.
                    Some(To::OnePdf) if files.len() == 1 => {
                        if let Some(ring) = &self.ring {
                            ring.say(Say::Failed {
                                what: tr!("只选了 1 个", "Only 1 selected").into(),
                                then: tr!("合成要选几个文件", "Select more files").into(),
                            });
                        }
                    }
                    Some(to) => self.add(files, to, true),
                    None => {}
                }
            }
            Word::Asked(number, to) => {
                if let Some((_, files, _)) = self.question.take_if(|q| q.0 == number) {
                    if let Some(to) = to {
                        self.comes();
                        self.add(files, to, true);
                    }
                }
            }
            Word::Clicked => {
                if self.asks.iter().any(|j| Some(j.number) == self.on_ring) {
                    self.fetch();
                } else if let Some(made) = &self.ring_made {
                    reveal(made);
                }
            }
            Word::Worked(number, done) => self.worked(number, done),
            Word::End(_) => {}
        }
    }

    /// What is done from here on is told of at the pointer.
    fn comes(&mut self) {
        (self.on_ring, self.ring_made) = (None, None);
        if let Some(ring) = &self.ring {
            ring.here();
        }
    }

    /// One question at a time: another one takes the place of what was not answered.
    fn ask(&mut self, ask: Ask, files: Vec<PathBuf>) {
        if files.is_empty() {
            return;
        }
        self.question = None;
        self.questions += 1;
        let (words, number) = (self.words.clone(), self.questions);
        let said = move |to| {
            let _ = words.send(Word::Asked(number, to));
        };
        match ask::start(ask, files.clone(), &self.folder, self.dark, said) {
            Ok(asking) => self.question = Some((number, files, asking)),
            Err(e) => {
                self.comes();
                if let Some(ring) = &self.ring {
                    ring.say(Say::Failed {
                        what: tr!("没有打开", "Couldn’t open").into(),
                        then: work::say(&e),
                    });
                }
            }
        }
    }

    fn event(&mut self, event: Event) {
        match event {
            Event::Dropped { files, .. } => {
                for file in files.into_iter().filter_map(|f| f.path) {
                    let file = PathBuf::from(file);
                    if !self.picked.contains(&file) {
                        self.picked.push(file);
                    }
                }
            }
            Event::Clicked { id } => match id.as_str() {
                panel::CLEAR => self.picked.clear(),
                panel::CANCEL => self.cancel(),
                panel::FETCH => self.fetch(),
                panel::NOT => self.decline(),
                _ => {
                    let number = id.strip_prefix(panel::MAKE).and_then(|n| n.parse().ok());
                    if let Some(to) = number.and_then(work::numbered) {
                        let files = std::mem::take(&mut self.picked);
                        self.add(files, to, false);
                    }
                }
            },
            Event::Switched { id, on } => {
                if let Err(why) = self.set(&id, on) {
                    self.trouble = Some(why);
                }
            }
            Event::RowButton { list, row, .. } if list == panel::DONE => {
                let number: Option<usize> = row.strip_prefix('r').and_then(|n| n.parse().ok());
                let job = self.job.as_ref();
                let made = job.and_then(|j| j.results.get(number?)?.as_ref()?.as_ref().ok());
                if let Some(made) = made {
                    reveal(made);
                }
            }
            _ => {}
        }
    }

    fn set(&mut self, id: &str, on: bool) -> Result<(), Spoken> {
        let mut now = self.store.now;
        match id {
            panel::RING => now.ring = on,
            panel::MENU => now.menu = on,
            _ => return Ok(()),
        }
        self.store.change(now)?;
        self.apply();
        match &self.trouble {
            Some(why) if on => Err(why.clone()),
            _ => Ok(()),
        }
    }

    /// Whether 快捷圆环 has the ring now.
    fn is_elsewhere(&self) -> bool {
        self.served.is_some() && ring_link::is_here()
    }

    /// There is a ring and a menu, or none, as it is set. What is chosen in the menu, or dropped on another ring, is told of by
    /// the ring too, which then does nothing else.
    fn apply(&mut self) {
        let Settings { ring, menu } = self.store.now;
        self.trouble = None;
        if self.ring.is_none() || self.rings != ring {
            // There cannot be two at once.
            self.ring = None;
            let is_served = self.served.is_some();
            let ear = Ear {
                words: self.words.clone(),
                is_served,
            };
            let started = match (ring, menu || is_served) {
                (true, _) => Some(Ring::start(ear)),
                (_, true) => Some(Ring::quiet(ear)),
                _ => None,
            };
            match started {
                Some(Ok(started)) => {
                    started.dark(self.dark);
                    (self.ring, self.rings) = (Some(started), ring);
                }
                Some(Err(e)) => {
                    self.trouble = Some(Spoken::of(|| {
                        trf!(
                            "现在没有圆环：{}",
                            "The ring isn’t available now. {}",
                            work::say(&e)
                        )
                    }))
                }
                None => {}
            }
        } else if !ring && !menu && self.served.is_none() {
            self.ring = None;
        }
        if !menu {
            self.menu = None;
        } else if self.menu.is_none() {
            self.start_menu();
        }
    }

    fn start_menu(&mut self) {
        let words = self.words.clone();
        let chosen = move |files, number| {
            let _ = words.send(Word::Menu(files, number));
        };
        // One for all of its words: it may be another by the time the menu is there.
        let language = lang::current();
        let folder = self.folder.with_file_name("menu");
        match lang::with(language, || crate::menu::start(&folder, chosen)) {
            Ok(menu) => self.menu = Some((menu, language)),
            Err(e) => {
                self.trouble = Some(Spoken::of(|| {
                    trf!(
                        "右键菜单没有加上：{}",
                        "The right-click menu couldn’t be added. {}",
                        work::say(&e)
                    )
                }))
            }
        }
    }

    fn add(&mut self, mut files: Vec<PathBuf>, to: To, from_ring: bool) {
        if files.is_empty() {
            return;
        }
        if to == To::OnePdf {
            // File Explorer has the one that was grabbed first, whatever is seen there.
            files.sort_by_cached_key(|f| {
                in_order(&f.file_stem().unwrap_or_default().to_string_lossy())
            });
        }
        self.jobs += 1;
        self.waiting.push_back(Job {
            number: self.jobs,
            to,
            results: files.iter().map(|_| None).collect(),
            parts: vec![0.0; files.len()],
            fetched: None,
            lacks: false,
            sizes: (0, 0),
            files,
            ended: false,
            cancelled: false,
        });
        if from_ring {
            (self.on_ring, self.ring_made) = (Some(self.jobs), None);
            if let (Some(ring), true) = (&self.ring, self.running.is_some()) {
                ring.say(waits());
            }
        }
        self.next();
    }

    /// Starts the next one, if none is going.
    fn next(&mut self) {
        while self.running.is_none() {
            let Some(mut job) = self.waiting.pop_front() else {
                return;
            };
            let (words, number) = (self.words.clone(), job.number);
            let (files, may) = (job.files.clone(), self.may_fetch);
            let started = work::start(files, job.to, &self.folder, may, move |news| {
                let _ = words.send(Word::Worked(number, news));
            });
            match started {
                Ok(running) => self.running = Some(running),
                Err(e) => {
                    let why = || trf!("没有开始：{}", "Couldn’t start. {}", work::say(&e));
                    job.fails(&Spoken::of(why));
                    job.ended = true;
                }
            }
            self.job = Some(job);
            self.say();
        }
    }

    /// The person said yes: what waited for it goes first.
    fn fetch(&mut self) {
        self.may_fetch = true;
        for job in self.asks.drain(..).rev() {
            self.waiting.push_front(job);
        }
        self.next();
    }

    fn decline(&mut self) {
        let was_there = self.asks.drain(..).any(|j| Some(j.number) == self.on_ring);
        if let (Some(ring), true) = (&self.ring, was_there) {
            ring.say(Say::Failed {
                what: tr!("已取消", "Canceled").into(),
                then: String::new(),
            });
        }
    }

    fn worked(&mut self, number: u64, news: Option<News>) {
        let Some(job) = self.job.as_mut().filter(|j| j.number == number) else {
            return;
        };
        match news {
            Some(News::Fetched(part)) => job.fetched = Some(part),
            Some(News::Part(file, part)) => {
                job.fetched = None;
                if let Some(place) = job.parts.get_mut(file) {
                    *place = part;
                }
            }
            Some(News::Done(Done { file, result })) => {
                job.fetched = None;
                if let (Ok(made), Some(from), To::Smaller(_)) =
                    (&result, job.files.get(file), job.to)
                {
                    let bytes = |path: &Path| std::fs::metadata(path).map_or(0, |m| m.len());
                    if made != from {
                        job.sizes.0 += bytes(from);
                        job.sizes.1 += bytes(made);
                    }
                }
                if let Some(place) = job.results.get_mut(file) {
                    *place = Some(result.map_err(|[zh, en]| Spoken { zh, en }));
                }
            }
            // It is asked for when the process has ended: its end is not to be taken for that of the next one.
            Some(News::NoFfmpeg) => {
                job.lacks = true;
                return;
            }
            None => return self.ended(),
        }
        self.say();
    }

    fn ended(&mut self) {
        let Some(job) = &mut self.job else {
            return;
        };
        self.running = None;
        if job.lacks && !job.cancelled {
            job.lacks = false;
            if self.may_fetch {
                // The person said so while this one was looking.
                if let Some(job) = self.job.take() {
                    self.waiting.push_front(job);
                }
                return self.next();
            }
            if let (Some(ring), true) = (&self.ring, self.on_ring == Some(job.number)) {
                ring.say(asks());
            }
            self.asks.extend(self.job.take());
            return self.next();
        }
        // It ended, and whatever it said nothing of did not come about.
        let why = if job.cancelled {
            Text::new("已取消", "Canceled")
        } else {
            Text::new("意外中断了", "Stopped unexpectedly")
        };
        job.fails(&why.into());
        (job.ended, job.fetched) = (true, None);
        self.say();
        self.next();
    }

    fn cancel(&mut self) {
        let was_waiting = self
            .waiting
            .drain(..)
            .any(|j| Some(j.number) == self.on_ring);
        if let (Some(ring), true) = (&self.ring, was_waiting) {
            ring.say(Say::Failed {
                what: tr!("已取消", "Canceled").into(),
                then: String::new(),
            });
        }
        if let (Some(job), Some(running)) = (&mut self.job, self.running.as_mut()) {
            job.cancelled = true;
            running.stop();
        }
    }

    /// What stands where the ring was until something comes of it.
    fn holds(&self) -> Option<Say> {
        let on_ring = |job: &&Job| Some(job.number) == self.on_ring;
        if self.asks.iter().any(|job| on_ring(&job)) {
            return Some(asks());
        }
        if self.waiting.iter().any(|job| on_ring(&job)) {
            return Some(waits());
        }
        let job = self.job.as_ref().filter(on_ring);
        job.filter(|job| job.is_going()).map(Job::on_ring)
    }

    /// Says where the ring was how it goes.
    fn say(&mut self) {
        let Some(job) = self.job.as_ref().filter(|j| Some(j.number) == self.on_ring) else {
            return;
        };
        if job.ended {
            self.ring_made = job.made().map(Path::to_owned);
        }
        if let Some(ring) = &self.ring {
            ring.say(job.on_ring());
        }
    }

    fn draw(&mut self) {
        let Some(remote) = &self.panel else {
            return;
        };
        let tree = panel::of(&Look {
            picked: &self.picked,
            offers: &offers(&self.picked),
            job: self.job.as_ref(),
            waiting: self.waiting.len(),
            asks: self.asks.iter().map(|j| j.files.len()).sum(),
            settings: self.store.now,
            has_page: remote.takes_settings(),
            is_elsewhere: self.is_elsewhere(),
            trouble: self.trouble.as_deref(),
        });
        if self.drawn.as_ref() != Some(&tree) {
            remote.ui(tree.clone());
            self.drawn = Some(tree);
        }
    }
}

/// What the ring says of what waits for the one before it.
fn waits() -> Say {
    Say::Going {
        count: None,
        part: 0.0,
        what: tr!("等前一批做完", "Waiting").into(),
    }
}

/// What it says of what cannot be done without FFmpeg.
fn asks() -> Say {
    Say::Ask {
        what: tr!("还缺 FFmpeg", "Needs FFmpeg").into(),
        then: trf!("点这里下载 {}", "Download {}", panel::SIZE),
    }
}

/// By this, names are in the order people have them in: 2 before 10.
fn in_order(name: &str) -> Vec<((usize, String), String)> {
    // A number with more digits is larger, however many there are.
    let mut all = vec![((0, String::new()), String::new())];
    let mut in_number = false;
    for c in name.to_lowercase().chars() {
        let last = all.last_mut().expect("there is one from the start");
        if c.is_ascii_digit() {
            if !in_number {
                all.push(((0, String::new()), String::new()));
            }
            let (digits, number) = &mut all.last_mut().expect("one was there").0;
            if c != '0' || !number.is_empty() {
                number.push(c);
                *digits = number.len();
            }
        } else {
            last.1.push(c);
        }
        in_number = c.is_ascii_digit();
    }
    all
}

/// Opens the folder with it selected.
fn reveal(path: &Path) {
    use std::os::windows::process::CommandExt;
    // A path has no quotes in it.
    let what = format!("/select,\"{}\"", path.display());
    let _ = Command::new("explorer.exe").raw_arg(what).spawn();
}

#[cfg(test)]
mod tests;
