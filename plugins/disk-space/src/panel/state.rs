//! What the panel is about and what happens to it. It does nothing that takes long: that is a [`Work`], which its caller has done
//! on a thread, and what came of it comes back as a [`Done`].

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ft_plugin_guest::core::protocol::Level;
use ft_plugin_guest::core::ui::Event;
use lang::{tr, trf, Text};

use super::rings::{parse, Extra};
use super::shot::Shot;
use super::source::{Entry, Id, Kind, Reading, ROOT};
use super::words;
use crate::desktop::{Binned, Desktop, Drive, Seen};
use crate::guard::Verdict;

/// Rows of the list. Who looks for a smaller one opens its folder or types its name.
pub const ROWS: usize = 200;
/// How long a question is there before a click can answer it.
const SURE: Duration = Duration::from_millis(500);

/// What may take long.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Work {
    Drives,
    Choose,
    Start {
        turn: u32,
        root: PathBuf,
    },
    /// The scan has ended: how full the drives are now.
    Settle {
        turn: u32,
    },
    Reveal(PathBuf),
    Recycle {
        turn: u32,
        id: Id,
        path: PathBuf,
        seen: Seen,
        /// Why it had better stay, as the question said.
        told: Option<Text>,
    },
}

pub enum Done {
    Drives(Vec<Drive>),
    Chosen(Option<PathBuf>),
    Started(u32, io::Result<Arc<dyn Reading>>),
    Settled(u32, Vec<Drive>),
    /// None when another one was still being moved, of a panel before this one.
    Recycled(u32, Id, Option<Binned>),
    Revealed,
}

pub enum View {
    Start,
    Look(Box<Look>),
}

/// A drive or a folder that is looked at.
pub struct Look {
    pub root: PathBuf,
    /// None until it is open.
    pub reading: Option<Arc<dyn Reading>>,
    pub open: Id,
    /// The file that was pressed last.
    pub marked: Option<Id>,
    /// The person ended the scan, so not all was read.
    pub stopped: bool,
    /// The scan has ended, and how full the drives were then is known.
    pub settled: bool,
    /// What went to the recycle bin after that, and still is on the drive.
    pub binned: u64,
    pub verdict: Option<Verdict>,
    pub step: Step,
    /// When the question came up.
    pub asked: Option<Instant>,
    /// Something was moved, and nothing was opened or marked since: a second press is not to take the folder it was in.
    pub after: bool,
    pub shot: Shot,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Look,
    /// Whether this is to go to the recycle bin.
    Ask(Target),
    Moving(Target),
}

/// What the actions are about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub id: Id,
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    pub files: u64,
    pub folder: bool,
    /// Why it had better stay.
    pub careful: Option<Text>,
    /// What it was when the question was put.
    pub seen: Seen,
}

/// What was typed before a scan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Meant {
    Nothing,
    Place(PathBuf),
    NoDrive(char),
    Unknown,
}

/// What the person is told, kept as what it is about: the language may change meanwhile.
enum Said {
    /// It may not be moved.
    Never(Text),
    /// The thing with this name is not there any more.
    Missing(String),
    /// This place could not be opened.
    Closed(PathBuf),
    Moved {
        name: String,
        size: u64,
        /// None: it did not begin.
        binned: Option<Binned>,
    },
}

pub struct State {
    desktop: Arc<dyn Desktop>,
    /// The drive Windows is on, such as `C:`.
    system: String,
    /// FinalTools draws rings.
    pub rings: bool,
    /// It draws small cards of dials.
    pub stacks: bool,
    pub drives: Option<Vec<Drive>>,
    pub view: View,
    pub choosing: bool,
    text: String,
    /// What was done already of what is in the box. Only what follows it is new.
    spent: Option<String>,
    /// Which scan of this panel this is.
    turn: u32,
    /// What came of the last thing the person did, until the next one.
    said: Option<Said>,
    /// The scans nobody looks at any more.
    over: Vec<Arc<dyn Reading>>,
}

impl State {
    pub fn new(desktop: Arc<dyn Desktop>, system: String, rings: bool, stacks: bool) -> State {
        State {
            desktop,
            system,
            rings,
            stacks,
            drives: None,
            view: View::Start,
            choosing: false,
            text: String::new(),
            spent: None,
            turn: 0,
            said: None,
            over: Vec::new(),
        }
    }

    /// The scans that are over. Letting go of one waits for its threads, which a drive may hold up: for a thread.
    pub fn over(&mut self) -> Vec<Arc<dyn Reading>> {
        std::mem::take(&mut self.over)
    }

    pub fn said(&self) -> Option<(String, Level)> {
        let text = match self.said.as_ref()? {
            Said::Moved { name, size, binned } => return Some(moved(name, *size, *binned)),
            Said::Never(why) => why.to_string(),
            Said::Missing(name) => {
                let name = words::quoted(name);
                trf!(
                    "找不到{name}了，请重新扫描后再看",
                    "Couldn’t find {name}. Scan again to see what’s there now"
                )
            }
            Said::Closed(root) => {
                let what = words::quoted(&self.title(root));
                trf!(
                    "打不开{what}，它可能不在了，或没有权限",
                    "Couldn’t open {what}. It might be gone, or you might not have permission"
                )
            }
        };
        Some((text, Level::Warning))
    }

    /// What is kept of a scan has names in the language it was made in.
    pub fn language(&mut self) {
        if let View::Look(look) = &mut self.view {
            look.shot.forget();
        }
    }

    pub fn turn(&self) -> u32 {
        self.turn
    }

    pub fn typed(&mut self, text: &str) {
        let before = self.text().to_string();
        self.text = text.into();
        let looks = matches!(self.view, View::Look(_));
        let spent = self.spent.take();
        self.spent = spent.filter(|s| match looks {
            true => !text.is_empty() && (text.starts_with(s.as_str()) || s.starts_with(text)),
            false => s == text,
        });
        self.said = None;
        if self.text() != before && !self.text().is_empty() {
            self.unmark();
        }
    }

    /// Something else is looked for.
    fn unmark(&mut self) {
        if let View::Look(look) = &mut self.view {
            if look.step == Step::Look && look.marked.take().is_some() {
                self.aim();
            }
        }
    }

    /// What is typed besides what was used already.
    pub fn text(&self) -> &str {
        let new = match &self.spent {
            // What is left of it is on its way out of the box.
            Some(spent) => self.text.strip_prefix(spent.as_str()).unwrap_or_default(),
            None => &self.text,
        };
        new.trim()
    }

    pub fn meant(&self) -> Meant {
        let text = self.text().trim_matches('"').trim();
        if text.is_empty() {
            return Meant::Nothing;
        }
        let letter = text.trim_end_matches(['\\', '/']).trim_end_matches(':');
        if let (1, Some(c)) = (letter.len(), letter.chars().next()) {
            if !c.is_ascii_alphabetic() {
                return Meant::Unknown;
            }
            let root = PathBuf::from(format!("{}:\\", c.to_ascii_uppercase()));
            let known = self.drives.is_none() || self.drive(&root).is_some();
            return if known {
                Meant::Place(root)
            } else {
                Meant::NoDrive(c.to_ascii_uppercase())
            };
        }
        // Whether it is there is found out when it is opened: a server that does not answer would hold up what is typed.
        match std::path::absolute(text) {
            Ok(path) if Path::new(text).is_absolute() => Meant::Place(path.components().collect()),
            _ => Meant::Unknown,
        }
    }

    pub fn drive(&self, root: &Path) -> Option<&Drive> {
        let same = |d: &&Drive| {
            let (a, b) = (d.root.to_string_lossy(), root.to_string_lossy());
            a.eq_ignore_ascii_case(&b)
        };
        self.drives.iter().flatten().find(same)
    }

    pub fn system_drive(&self) -> Option<&Drive> {
        let all = self.drives.iter().flatten();
        all.clone()
            .find(|d| self.is_system(&d.root))
            .or_else(|| all.clone().next())
    }

    fn is_system(&self, root: &Path) -> bool {
        letter(root).eq_ignore_ascii_case(&self.system)
    }

    /// What a drive or a folder that is looked at is called.
    pub fn title(&self, root: &Path) -> String {
        if !is_drive(root) {
            let name = root.file_name().unwrap_or(root.as_os_str());
            return words::title(&name.to_string_lossy());
        }
        let place = letter(root);
        if place.len() != 2 {
            return words::title(&place);
        }
        let label = self.drive(root).map_or("", |d| d.label.trim());
        let name = match label {
            _ if self.is_system(root) => tr!("系统盘", "System Drive"),
            "" => tr!("本地磁盘", "Local Disk"),
            label => label,
        };
        words::title(&format!("{name} ({place})"))
    }

    pub fn event(&mut self, event: Event) -> Option<Work> {
        self.said = None;
        match event {
            Event::Clicked { id } => match id.as_str() {
                "rings" => self.act("up"),
                // The second click of a double click on the button that asked: neither answer is meant.
                "yes" | "no" if self.just_asked() => None,
                id => self.act(id),
            },
            Event::Acted { action, .. } => self.act(&action),
            Event::RowButton { list, row, .. } if list == "drives" => self.look_at(&row),
            Event::RowClicked { list, row } if list == "drives" || list == "more" => {
                self.look_at(&row)
            }
            Event::RowClicked { row, .. } => self.press(&row),
            Event::SliceClicked { slice, .. } => self.press(&slice),
            // Told only where no action takes Enter: with the text the panel was opened with, and at a question, whose only action is
            // the one for Esc.
            Event::Entered { .. } => match &self.view {
                View::Start if self.meant() != Meant::Nothing => self.act("go"),
                View::Look(look) if matches!(look.step, Step::Ask(_)) => self.act("no"),
                _ => None,
            },
            _ => None,
        }
    }

    fn just_asked(&self) -> bool {
        let View::Look(look) = &self.view else {
            return false;
        };
        look.asked.is_some_and(|asked| asked.elapsed() < SURE)
    }

    fn act(&mut self, action: &str) -> Option<Work> {
        let View::Look(look) = &mut self.view else {
            return match action {
                "go" => match self.meant() {
                    Meant::Place(root) => Some(self.begin(root)),
                    Meant::Nothing => {
                        let root = self.system_drive()?.root.clone();
                        Some(self.begin(root))
                    }
                    Meant::NoDrive(_) | Meant::Unknown => None,
                },
                "choose" if !self.choosing => {
                    self.choosing = true;
                    Some(Work::Choose)
                }
                "again" => Some(Work::Drives),
                _ => None,
            };
        };
        match (&look.step, action) {
            (Step::Moving(_), _) => None,
            (Step::Ask(target), "yes") => {
                let work = Work::Recycle {
                    turn: self.turn,
                    id: target.id,
                    path: target.path.clone(),
                    seen: target.seen.clone(),
                    told: target.careful,
                };
                look.step = Step::Moving(target.clone());
                Some(work)
            }
            (Step::Ask(_), "no") => {
                look.step = Step::Look;
                None
            }
            (Step::Look, "first") => {
                let first = self.first()?.clone();
                self.press_entry(&first);
                // Also of a file: what was looked for is found.
                self.spend();
                None
            }
            (Step::Look, "where") => look.target().map(|t| Work::Reveal(t.path)),
            (Step::Look, "move") => {
                self.ask();
                None
            }
            // At the question it is the middle of the rings: something else is looked at.
            (Step::Look | Step::Ask(_), "up") => {
                let up = look.reading.as_ref()?.parent(look.open)?;
                self.open(up);
                None
            }
            (Step::Look, "stop") if look.scanning() => {
                look.reading.as_ref()?.stop();
                look.stopped = true;
                None
            }
            (Step::Look, "rescan") => {
                let root = look.root.clone();
                Some(self.begin(root))
            }
            (Step::Look, "drives") => Some(self.leave()),
            _ => None,
        }
    }

    /// To the drives, and how full they are by now.
    fn leave(&mut self) -> Work {
        self.end();
        self.spend();
        self.view = View::Start;
        Work::Drives
    }

    /// Nobody waits for the scan any more.
    pub fn end(&mut self) {
        if let View::Look(look) = &mut self.view {
            if let Some(reading) = look.reading.take() {
                reading.stop();
                self.over.push(reading);
            }
        }
    }

    fn spend(&mut self) {
        self.spent = (!self.text.is_empty()).then(|| self.text.clone());
    }

    fn look_at(&mut self, row: &str) -> Option<Work> {
        let View::Start = self.view else { return None };
        let mut drives = self.drives.iter().flatten().enumerate();
        let root = drives
            .find(|(n, d)| drive_key(*n, d) == row)?
            .1
            .root
            .clone();
        Some(self.begin(root))
    }

    fn begin(&mut self, root: PathBuf) -> Work {
        self.end();
        self.spend();
        self.turn += 1;
        self.view = View::Look(Box::new(Look {
            root: root.clone(),
            reading: None,
            open: ROOT,
            marked: None,
            stopped: false,
            settled: false,
            binned: 0,
            verdict: None,
            step: Step::Look,
            asked: None,
            after: false,
            shot: Shot::default(),
        }));
        Work::Start {
            turn: self.turn,
            root,
        }
    }

    /// A row or a slice was pressed: a folder is opened, a file marked.
    fn press(&mut self, key: &str) -> Option<Work> {
        let View::Look(look) = &mut self.view else {
            return None;
        };
        let entry = look.reading.as_ref()?.entry(parse(key)?)?;
        match look.step {
            Step::Moving(_) => return None,
            // Something else is looked at, so the question is over.
            Step::Ask(_) => look.step = Step::Look,
            Step::Look => {}
        }
        self.press_entry(&entry);
        None
    }

    fn press_entry(&mut self, entry: &Entry) {
        let View::Look(look) = &mut self.view else {
            return;
        };
        match entry.kind {
            Kind::Folder => self.open(entry.id),
            Kind::File => {
                look.marked = (look.marked != Some(entry.id)).then_some(entry.id);
                look.after = false;
                self.aim();
            }
            Kind::Small => {}
        }
    }

    fn open(&mut self, id: Id) {
        self.spend();
        if let View::Look(look) = &mut self.view {
            (look.open, look.marked, look.step) = (id, None, Step::Look);
            look.after = false;
        }
        self.aim();
    }

    /// Whether what the actions are about may be moved. Kept, for the panel is drawn often.
    fn aim(&mut self) {
        if let View::Look(look) = &mut self.view {
            let target = look.target().filter(|t| t.id != ROOT);
            look.verdict = target.map(|t| self.desktop.verdict(&t.path));
        }
    }

    /// What can be asked about: the marked file, else the open folder. Not where the person means something else: while they look
    /// for a name, or right after a move.
    pub fn aimed(&self) -> Option<Target> {
        let View::Look(look) = &self.view else {
            return None;
        };
        let folder = look.open != ROOT && !look.after && self.text().is_empty();
        (look.marked.is_some() || folder).then(|| look.target())?
    }

    fn ask(&mut self) {
        self.aim();
        let Some(mut target) = self.aimed() else {
            return;
        };
        let View::Look(look) = &mut self.view else {
            return;
        };
        target.careful = match look.verdict {
            None => return,
            Some(Verdict::Allowed) => None,
            Some(Verdict::Careful(why)) => Some(why),
            Some(Verdict::Never(why)) => {
                self.said = Some(Said::Never(why));
                return;
            }
        };
        let Some(seen) = self.desktop.seen(&target.path) else {
            self.said = Some(Said::Missing(target.name));
            return;
        };
        // Something else has its name by now, and what the question would say is of the one before.
        if seen.is_folder() != target.folder {
            let binned = Some(Binned::Changed);
            let (name, size) = (target.name, 0);
            self.said = Some(Said::Moved { name, size, binned });
            return;
        }
        // Of a file as it is now. A further name of one that the scan has counted takes up nothing.
        let counted = target.size > 0 || !seen.is_shared();
        if let Some(takes) = seen.takes().filter(|_| counted) {
            target.size = takes;
        }
        target.seen = seen;
        look.asked = Some(Instant::now());
        look.step = Step::Ask(target);
    }

    pub fn did(&mut self, done: Done) -> Option<Work> {
        if let View::Look(look) = &mut self.view {
            look.shot.forget();
        }
        match done {
            Done::Drives(drives) => self.drives = Some(drives),
            Done::Chosen(folder) => {
                self.choosing = false;
                // They may have gone on without it.
                if let (View::Start, Some(folder)) = (&self.view, folder) {
                    return Some(self.begin(folder));
                }
            }
            Done::Started(turn, result) => return self.started(turn, result),
            // One of a scan before this may come late, with what the drives had then.
            Done::Settled(turn, drives) if turn == self.turn => {
                if let View::Look(look) = &mut self.view {
                    look.settled = true;
                    self.drives = Some(drives);
                }
            }
            Done::Recycled(turn, id, binned) if turn == self.turn => {
                return self.recycled(id, binned)
            }
            Done::Settled(..) | Done::Recycled(..) | Done::Revealed => {}
        }
        None
    }

    fn started(&mut self, turn: u32, result: io::Result<Arc<dyn Reading>>) -> Option<Work> {
        let View::Look(look) = &mut self.view else {
            self.over.extend(result);
            return None;
        };
        if turn != self.turn || look.reading.is_some() {
            self.over.extend(result);
            return None;
        }
        match result {
            Ok(reading) => {
                look.reading = Some(reading);
                self.aim();
                None
            }
            Err(_) => {
                let root = look.root.clone();
                self.view = View::Start;
                // What was typed is still there to be put right.
                self.spent = None;
                self.said = Some(Said::Closed(root));
                Some(Work::Drives)
            }
        }
    }

    fn recycled(&mut self, id: Id, binned: Option<Binned>) -> Option<Work> {
        let View::Look(look) = &mut self.view else {
            return None;
        };
        let Step::Moving(target) = std::mem::replace(&mut look.step, Step::Look) else {
            return None;
        };
        let reading = look.reading.clone()?;
        // It may have grown while it was being read.
        let size = reading.entry(id).map_or(target.size, |e| e.size);
        let settled = look.settled;
        self.said = Some(Said::Moved {
            size: if target.folder { size } else { target.size },
            name: target.name,
            binned,
        });
        if !matches!(binned, Some(Binned::Done | Binned::Gone | Binned::Deleted)) {
            self.aim();
            return None;
        }
        self.take_out(&*reading, id);
        let View::Look(look) = &mut self.view else {
            return None;
        };
        if binned != Some(Binned::Done) {
            // What it took up is free now.
            return settled.then_some(Work::Settle { turn: self.turn });
        }
        // Before that the scan may still come to the recycle bin and count it there.
        if settled {
            look.binned += size;
        }
        None
    }

    /// It is not there any more. What it was in is open then.
    fn take_out(&mut self, reading: &dyn Reading, id: Id) {
        let View::Look(look) = &mut self.view else {
            return;
        };
        let mut above = Some(look.open);
        while let Some(at) = above.filter(|at| *at != id) {
            above = reading.parent(at);
        }
        if above.is_some() {
            look.open = reading.parent(id).unwrap_or(ROOT);
        }
        reading.remove(id);
        look.marked = look.marked.filter(|m| reading.entry(*m).is_some());
        look.after = true;
        self.aim();
    }

    /// A moment has passed. What is to be done for the scan that has ended, if it has.
    pub fn beat(&mut self) -> Option<Work> {
        let View::Look(look) = &self.view else {
            return None;
        };
        let ended = look.reading.is_some() && !look.scanning();
        (ended && !look.settled).then_some(Work::Settle { turn: self.turn })
    }

    /// Whether what is shown may change by itself.
    pub fn is_live(&self) -> bool {
        matches!(&self.view, View::Look(look) if look.reading.is_some() && !look.settled)
    }

    /// The scan that is looked at.
    pub fn reading(&self) -> Option<Arc<dyn Reading>> {
        match &self.view {
            View::Look(look) => look.reading.clone(),
            View::Start => None,
        }
    }

    /// Asks the scan what there is to show, where that has changed.
    pub fn refresh(&mut self) {
        let Some(reading) = self.reading() else {
            return;
        };
        let View::Look(look) = &mut self.view else {
            return;
        };
        let mut shot = std::mem::take(&mut look.shot);
        if let View::Look(look) = &self.view {
            let name = |e: &Entry| self.name(look, e);
            shot.take(&*reading, look.open, || self.extras(look), name);
            shot.find(&*reading, &self.text().to_lowercase(), name);
        }
        if let View::Look(look) = &mut self.view {
            look.shot = shot;
        }
    }

    /// What is listed: what is in the open folder, or what of it has the name that is typed.
    pub fn listed<'a>(&self, look: &'a Look) -> &'a [Entry] {
        if self.text().is_empty() {
            &look.shot.inside.entries
        } else {
            &look.shot.found
        }
    }

    /// What Enter opens or marks: the first that is listed.
    pub fn first(&self) -> Option<&Entry> {
        let View::Look(look) = &self.view else {
            return None;
        };
        self.listed(look).iter().find(|e| e.kind != Kind::Small)
    }

    pub fn name(&self, look: &Look, entry: &Entry) -> String {
        if entry.id == ROOT {
            self.title(&look.root)
        } else if is_drive(&look.root) && entry.name.eq_ignore_ascii_case("$Recycle.Bin") {
            tr!("回收站", "Recycle Bin").into()
        } else {
            words::title(&entry.name)
        }
    }

    /// What takes up the drive besides what was found, once that is known.
    fn extras(&self, look: &Look) -> Vec<Extra> {
        let Some(reading) = look.reading.as_ref().filter(|_| look.open == ROOT) else {
            return Vec::new();
        };
        let mut extras = Vec::new();
        if let Some(drive) = self
            .drive(&look.root)
            .filter(|_| look.settled && !look.stopped)
        {
            let used = drive.total.saturating_sub(drive.free);
            let found = reading.entry(ROOT).map_or(0, |e| e.size);
            let other = used.saturating_sub(found).saturating_sub(look.binned);
            if other > used / 100 {
                extras.push(Extra {
                    id: "other",
                    label: tr!("其他占用", "Other"),
                    about: tr!(
                        "系统保留或没有权限查看",
                        "Reserved by Windows, or you don’t have permission to see it"
                    ),
                    size: other,
                });
            }
        }
        if look.binned > 0 && is_drive(&look.root) {
            extras.push(Extra {
                id: "binned",
                label: tr!("刚移到回收站的", "Just moved to Recycle Bin"),
                about: tr!("清空后才会腾出空间", "Empty it to free the space"),
                size: look.binned,
            });
        }
        extras
    }
}

impl Look {
    pub fn scanning(&self) -> bool {
        self.reading.as_ref().is_some_and(|r| !r.progress().done)
    }

    /// The marked file, or the open folder.
    pub fn target(&self) -> Option<Target> {
        let reading = self.reading.as_ref()?;
        let id = self.marked.unwrap_or(self.open);
        let entry = reading.entry(id)?;
        let path = reading.path(id)?;
        // The scan's own name of its root is a path where that is a drive.
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
        Some(Target {
            id,
            name: name.unwrap_or(entry.name),
            path,
            size: entry.size,
            files: entry.files,
            folder: entry.kind == Kind::Folder,
            careful: None,
            seen: Seen::default(),
        })
    }
}

/// What came of a move, and whether that is as it was meant.
fn moved(name: &str, size: u64, binned: Option<Binned>) -> (String, Level) {
    let name = words::quoted(name);
    let not = |why: &str| (trf!("没有移走：{why}", "Not moved: {why}"), Level::Warning);
    match binned {
        Some(Binned::Done) => {
            let size = words::size(size);
            let said = trf!("{name}已移到回收站，清空后腾出 {size}", "{name} is in the Recycle Bin. Empty it to free {size}");
            (said, Level::Info)
        }
        Some(Binned::Gone) => (trf!("{name}已经不在了，已从这里去掉", "{name} no longer exists and was removed from here"), Level::Info),
        Some(Binned::Deleted) => {
            let said = trf!("{name}没有进回收站，已经被直接删除，不能还原", "{name} was deleted permanently, not moved to the Recycle Bin. It can’t be restored");
            (said, Level::Warning)
        }
        Some(Binned::WouldDelete) => {
            not(tr!("回收站放不下它，删掉就找不回来了。真的要删，请打开所在位置自己删", "the Recycle Bin can’t hold it, so you couldn’t restore it. To delete it anyway, use File Explorer"))
        }
        Some(Binned::Changed) => not(tr!("它和扫描时不一样了，请重新扫描后再看", "it has changed since the scan. Scan again to see it as it is now")),
        Some(Binned::Warned) => not(tr!("现在有了新的提醒，请再按一次，看过再决定", "there’s a new warning. Choose the command again and read it before you decide")),
        Some(Binned::Refused) => not(tr!("它正在使用，或没有权限。关掉用到它的程序再试一次", "it’s in use, or you don’t have permission. Quit the app that uses it, then try again")),
        None => (tr!("上一次还没移完，请等一会儿再试", "The last move isn’t finished. Try again in a moment").into(), Level::Warning),
    }
}

/// The top of a drive or of a share, which never goes anywhere.
pub fn is_drive(path: &Path) -> bool {
    path.parent().is_none()
}

/// `C:` of `C:\`.
fn letter(root: &Path) -> String {
    let root = root.to_string_lossy();
    root.trim_end_matches('\\').into()
}

/// The same for a drive however many others come and go.
pub fn drive_key(n: usize, drive: &Drive) -> String {
    match drive.root.to_string_lossy().chars().next() {
        Some(c) if c.is_ascii_alphabetic() => format!("drive-{c}"),
        _ => format!("drive-{n}"),
    }
}
