//! The part that stays: hears what the trigger, the panel and the windows say, one after another on a thread of its own, and
//! has the windows show it. FinalTools never waits for it.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use explorer_trigger::{Act, From, Item, Options, Trigger, What};
use ft_plugin_guest::core::protocol::{Level, MAX_NOTICE};
use ft_plugin_guest::core::settings::{Page, Value};
use ft_plugin_guest::core::ui::Event;
use ft_plugin_guest::{Remote, Shown};
use lang::{tr, Text};
use preview_window::desk::{self, Rules, Subject};
use preview_window::Order;

use crate::page;
use crate::panel::{self, Look};
use crate::settings::{Refused, Store, Trouble};
use crate::shown::{Leaving, Running, Said};

/// Characters the field for an extension keeps. More are refused all the same.
const DRAFT: usize = 64;

/// So long after a file is wanted beside the results, or none any more, the process is asked whether it is there: some files take
/// longer than that to be read. As long after that it is taken for one that hangs, which is before FinalTools gives it up.
const LATE: Duration = Duration::from_secs(3);

const SILENT: Text = Text::new(
    "预览没有响应，请重新选择文件",
    "The preview stopped responding. Select the file again.",
);
const CRASHED: Text = Text::new(
    "预览意外结束了，请重新选择文件",
    "The preview quit unexpectedly. Select the file again.",
);
const NOT_STARTED: Text = Text::new(
    "预览没有启动，请再试一次",
    "The preview didn’t start. Try again.",
);

pub(crate) enum Word {
    /// There is a way to the person now, without a panel.
    Way(Remote),
    /// The person reads another language from now on, if it is another.
    Language,
    /// Answered when the panel has something on it.
    Open(Remote, Sender<()>),
    Event(Event),
    Close,
    /// Whether FinalTools is dark, and the file that is wanted beside its results now, or none any more.
    Beside(Remote, bool, Option<Shown>),
    /// The person looks at the page of the settings, or no more.
    Sheet(Option<Remote>),
    Page(Sender<Page>),
    /// A row of it was set. Answered when that counts.
    Set(String, Value, Sender<Result<(), String>>),
    /// What the process of this number with the windows says; None when it is gone.
    Said(u64, Option<Said>),
    Act(Act),
    /// The trigger of this number ended by itself.
    Broke(u64),
    /// Everything is to end. Answered when the windows have.
    End(Sender<()>),
}

/// The words are taken until [`Word::End`].
pub(crate) fn start(data: PathBuf) -> Sender<Word> {
    let (words, heard) = channel();
    let to = words.clone();
    std::thread::spawn(move || {
        let mut resident = Resident::new(data, to);
        resident.apply();
        resident.listen();
        resident.run(&heard);
    });
    words
}

struct Resident {
    words: Sender<Word>,
    data: PathBuf,
    store: Store,
    /// It was told that something is wrong with the settings.
    told: bool,
    trigger: Option<Trigger>,
    /// Counts the triggers.
    triggers: u64,
    works: bool,
    /// None while it is closed.
    panel: Option<Remote>,
    /// Whether FinalTools has a page for the settings, so that the panel has none.
    apart: fn(&Remote) -> bool,
    /// The way to that page while it is looked at, and what it shows.
    sheet: Option<(Remote, Page)>,
    draft: String,
    refused: Option<Refused>,
    running: Option<Running>,
    /// The number of that process. Of the others only is heard when the one that waits is gone.
    process: u64,
    /// Started and waiting for the first file, as Windows may take longer to start one than a person who pressed Space waits.
    /// It has seen no file. There is none while there is a preview, or while nobody asks for one: Space does nothing, and
    /// FinalTools has not wanted a file beside its results.
    spare: Option<(u64, Running)>,
    /// Counts the processes with the windows.
    processes: u64,
    /// What the windows go by.
    rules: Rules,
    /// The windows are gone though nobody closed them, for this reason.
    broken: Option<Text>,
    /// What is wanted beside FinalTools' results. There is a process then.
    beside: Option<Beside>,
    /// What was wanted there last, by its number, and why there is nothing.
    lost: Option<(Remote, u32, Text)>,
    /// There was such a file, so there will be another.
    asked: bool,
    /// By when something is to be heard of what is beside the results, and the number the process was asked with if it is there.
    late: Option<(Instant, Option<u64>)>,
    /// Counts those questions: an answer may come when there is another one already.
    questions: u64,
}

/// The file beside the results.
struct Beside {
    remote: Remote,
    number: u32,
}

impl Resident {
    fn new(data: PathBuf, words: Sender<Word>) -> Resident {
        Resident {
            words,
            store: Store::open(&data),
            data,
            told: false,
            trigger: None,
            triggers: 0,
            works: true,
            panel: None,
            apart: Remote::takes_settings,
            sheet: None,
            draft: String::new(),
            refused: None,
            running: None,
            process: 0,
            spare: None,
            processes: 0,
            rules: Rules {
                language: Some(lang::current()),
                ..Rules::default()
            },
            broken: None,
            beside: None,
            lost: None,
            asked: false,
            late: None,
            questions: 0,
        }
    }

    fn run(mut self, heard: &Receiver<Word>) {
        loop {
            let word = match self.late {
                Some((late, _)) => {
                    heard.recv_timeout(late.saturating_duration_since(Instant::now()))
                }
                None => heard.recv().map_err(RecvTimeoutError::from),
            };
            let word = match word {
                Ok(word) => word,
                Err(RecvTimeoutError::Timeout) => {
                    self.is_late();
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            };
            if let Word::End(done) = word {
                let spare = self.spare.take().map(|(_, spare)| spare);
                // Told both before either is waited for.
                let all = [self.forget(), spare].map(|r| r.map(Running::dismiss));
                all.into_iter().flatten().for_each(Leaving::wait);
                let _ = done.send(());
                return;
            }
            self.hear(word);
        }
    }

    fn hear(&mut self, word: Word) {
        match word {
            Word::Way(remote) => return self.warn(&remote),
            // The windows are told with the rest of what they go by.
            Word::Language => {
                if let Some((remote, number, says)) = &self.lost {
                    remote.no_preview(*number, says);
                }
                self.apply();
            }
            Word::Open(remote, done) => {
                self.look();
                self.warn(&remote);
                self.panel = Some(remote);
                self.refused = None;
                self.draw();
                let _ = done.send(());
                return;
            }
            // The windows have nothing to do with the panel.
            Word::Close => self.panel = None,
            Word::Sheet(sheet) => {
                if sheet.is_some() {
                    self.look();
                }
                self.sheet = sheet.map(|remote| (remote, Page::new()));
                return;
            }
            Word::Page(done) => {
                let page = page::of(&self.now(true, false));
                // Who asked may have given up.
                if done.send(page.clone()).is_ok() {
                    if let Some((_, shown)) = &mut self.sheet {
                        *shown = page;
                    }
                }
            }
            Word::Set(id, value, done) => {
                let set = self.turn(&id, value);
                self.draw_panel();
                // The page is asked for next.
                let _ = done.send(set);
                return;
            }
            Word::Event(event) => self.event(event),
            Word::Beside(remote, dark, file) => {
                self.warn(&remote);
                match file {
                    Some(file) => self.beside(remote, dark, file),
                    None => self.over(),
                }
            }
            Word::Said(number, said) => {
                if self.spare.as_ref().is_some_and(|(n, _)| *n == number) {
                    // It has nothing to say, so it is gone. The next one is started after the next preview.
                    self.spare = None;
                    return;
                }
                if number != self.process {
                    return;
                }
                self.said(said);
            }
            Word::Act(act) => self.act(act),
            Word::Broke(number) => {
                if number != self.triggers {
                    return;
                }
                (self.trigger, self.works) = (None, false);
                // Nothing says any more what the preview is to follow.
                self.go_on(&Order::Close);
            }
            Word::End(_) => {}
        }
        self.draw();
    }

    fn now(&self, apart: bool, beside: bool) -> Look<'_> {
        Look {
            settings: self.store.now(),
            trouble: self.store.trouble(),
            works: self.works,
            draft: &self.draft,
            refused: self.refused.as_ref(),
            broken: self.broken.as_deref(),
            beside,
            apart,
        }
    }

    fn draw(&mut self) {
        self.draw_panel();
        if self.sheet.is_some() {
            let page = page::of(&self.now(true, false));
            if let Some((remote, shown)) = self.sheet.as_mut().filter(|(_, s)| *s != page) {
                remote.settings(page.clone());
                *shown = page;
            }
        }
    }

    fn draw_panel(&self) {
        if let Some(remote) = &self.panel {
            let look = self.now((self.apart)(remote), remote.takes_previews());
            remote.ui(panel::of(&look));
        }
    }

    /// Sets a row of the page.
    fn turn(&mut self, id: &str, value: Value) -> Result<(), String> {
        let set = match (id, value) {
            (_, Value::On(on)) => self.change(|s| s.switch(id, on)),
            (panel::EXTENSION, Value::Text(name)) if name.trim().is_empty() => Ok(()),
            (panel::EXTENSION, Value::Text(name)) => self.change(|s| s.add(&name)),
            (panel::UNDERSTOOD, _) => self.store.seen(),
            (panel::LOOK | panel::RETRY, _) => {
                self.click(id);
                Ok(())
            }
            _ => self.change(|s| {
                s.skip.retain(|extension| page::row(extension) != id);
                Ok(())
            }),
        };
        set.map_err(|refused| refused.text())
    }

    /// Says once that the settings are not what they were, whether anybody opens the panel or not.
    fn warn(&mut self, remote: &Remote) {
        let what = match self.store.trouble() {
            Some(Trouble::Damaged(_)) => {
                tr!("文件预览的设置已损坏，现在使用默认设置。原来的内容已保留，打开面板查看。", "File Preview’s settings are damaged, so default settings are used. What was in them is kept. Open the panel to learn more.")
            }
            Some(Trouble::Unread) => tr!(
                "文件预览的设置文件打不开，现在使用默认设置。",
                "Couldn’t open File Preview’s settings file, so default settings are used."
            ),
            None => return,
        };
        if !std::mem::replace(&mut self.told, true) {
            remote.notify(what, Level::Warning);
        }
    }

    fn event(&mut self, event: Event) {
        match event {
            Event::Dropped { files, .. } => {
                let Some(file) = files.into_iter().next() else {
                    return;
                };
                self.forget_it();
                let name = file.name.clone();
                self.show(&Order::Show {
                    subject: Subject {
                        what: match file.path {
                            Some(_) => desk::What::File,
                            None => desk::What::Other,
                        },
                        path: file.path.map(Into::into),
                        name: name.into(),
                        title: file.name,
                        size: Some(file.size),
                        modified: None,
                        id: Vec::new(),
                    },
                    total: 1,
                    window: 0,
                    spot: None,
                    pressed: Some(preview_window::tick()),
                });
            }
            Event::Clicked { id } => self.click(&id),
            Event::Switched { id, on } => self.set(|s| s.switch(&id, on)),
            Event::Changed { id, value } if id == panel::EXTENSION => self.write(&value),
            Event::Submitted { id, value } if id == panel::EXTENSION => {
                self.write(&value);
                self.add();
            }
            Event::RowButton { list, row, .. } if list == panel::SKIP => self.set(|s| {
                s.skip.retain(|extension| panel::row(extension) != row);
                Ok(())
            }),
            _ => {}
        }
    }

    fn click(&mut self, id: &str) {
        match id {
            panel::ADD => self.add(),
            panel::UNDERSTOOD => self.refused = self.store.seen().err(),
            panel::LOOK => self.look(),
            panel::RETRY => match &self.trigger {
                Some(trigger) => trigger.retry(),
                None => self.listen(),
            },
            _ => {}
        }
    }

    fn write(&mut self, value: &str) {
        let value = value.chars().filter(|c| !c.is_control());
        self.draft = value.take(DRAFT).collect();
        self.refused = None;
    }

    fn add(&mut self) {
        let draft = self.draft.clone();
        self.set(|s| s.add(&draft));
        if self.refused.is_none() {
            self.draft.clear();
        }
    }

    fn set(&mut self, how: impl FnOnce(&mut crate::settings::Settings) -> Result<(), Refused>) {
        self.refused = self.change(how).err();
    }

    fn change(
        &mut self,
        how: impl FnOnce(&mut crate::settings::Settings) -> Result<(), Refused>,
    ) -> Result<(), Refused> {
        let done = self.store.change(how);
        self.apply();
        done
    }

    /// Reads the settings, if they could not be read before.
    fn look(&mut self) {
        self.store.look();
        self.apply();
    }

    /// What is set counts from now on, also for what is shown.
    fn apply(&mut self) {
        let options = self.options();
        if let Some(trigger) = &self.trigger {
            trigger.set(options);
        }
        self.prepare();
        let settings = self.store.now();
        let rules = Rules {
            skip: settings.skip.clone(),
            leave: settings.leave,
            likings: settings.likings.clone(),
            language: Some(lang::current()),
        };
        if self.rules == rules {
            return;
        }
        self.rules = rules;
        let order = Order::Rules(self.rules.clone());
        if self.running.as_mut().is_some_and(|r| !r.tell(&order)) {
            self.broke(SILENT);
        }
    }

    fn options(&self) -> Options {
        let settings = self.store.now();
        Options {
            on: settings.on,
            hold: settings.hold,
        }
    }

    /// Starts the trigger.
    fn listen(&mut self) {
        self.triggers += 1;
        let words = self.words.clone();
        let last = Last(self.triggers, words.clone());
        let started = Trigger::start(self.options(), move |act| {
            let _last = &last;
            let _ = words.send(Word::Act(act));
        });
        self.works = started.is_ok();
        self.trigger = started.ok();
    }

    fn act(&mut self, act: Act) {
        match act {
            Act::Works(works) => self.works = works,
            Act::Show(item, total, From { window, pressed }) => self.show(&Order::Show {
                spot: item.spot,
                subject: subject(item),
                total,
                window,
                pressed,
            }),
            Act::Total(total) => self.go_on(&Order::Total(total)),
            Act::Close => self.go_on(&Order::Close),
        }
    }

    /// In the windows there are, or in one that is opened for it.
    fn show(&mut self, order: &Order) {
        // Only who asks for a preview gets one.
        let asked = matches!(
            order,
            Order::Show {
                pressed: Some(_),
                ..
            }
        );
        if self.running.as_mut().is_some_and(|r| r.tell(order)) {
            self.broken = None;
            return;
        }
        // Of a process that does not listen, or of none.
        if !asked {
            return self.go_on(order);
        }
        self.lose(SILENT);
        self.begin(order);
    }

    /// In the process there is, or in one that is started for it. What File Explorer shows there stays as it is.
    fn beside(&mut self, remote: Remote, dark: bool, file: Shown) {
        let number = file.number;
        (self.asked, self.lost) = (true, None);
        self.beside = Some(Beside { remote, number });
        let subject = found(file.folder, &file.path);
        let order = Order::Beside {
            number,
            dark,
            subject,
        };
        // One that has just gone and is not heard of yet is not to take this file with it.
        let is_told = |r: &mut Running| r.is_there() && r.tell(&order);
        if self.running.as_mut().is_some_and(is_told) {
            self.broken = None;
        } else {
            self.forget_it();
            self.begin(&order);
        }
        // Counted from the first file that was not answered: whoever goes through many has a process that hangs found out as well.
        // There may be none.
        if self.beside.is_some() {
            self.late.get_or_insert_with(soon);
        }
    }

    /// Nothing is wanted there any more. The process goes with that, if there is no other preview in it.
    fn over(&mut self) {
        self.lost = None;
        if self.beside.take().is_none() {
            return;
        }
        let running = self.running.as_mut();
        if running.is_some_and(|r| r.tell(&Order::BesideOver)) {
            // It is to let go of the file. If it is empty it says so. What it was asked before that says nothing of it.
            if self.late.is_none_or(|(_, asked)| asked.is_some()) {
                self.late = Some(soon());
            }
        } else {
            self.broke(SILENT);
        }
    }

    fn is_late(&mut self) {
        let was_asked = self.late.is_some_and(|(_, asked)| asked.is_some());
        self.questions += 1;
        let ask = Order::Ask(self.questions);
        if !was_asked && self.running.as_mut().is_some_and(|r| r.tell(&ask)) {
            self.late = Some((soon().0, Some(self.questions)));
            return;
        }
        self.broke(SILENT);
        self.draw();
    }

    /// In a process that has nothing in it yet, in the place of the one there was.
    fn begin(&mut self, order: &Order) {
        self.dismiss();
        // One that has just gone, which is not heard of yet, would show nothing.
        let spare = self.spare.take();
        let spare = spare.and_then(|(n, mut spare)| spare.is_there().then_some((n, spare)));
        match spare.map_or_else(|| self.start(), Ok) {
            Ok((number, mut running)) => {
                if !running.tell(&Order::Rules(self.rules.clone())) || !running.tell(order) {
                    leave(running);
                    return self.broke(SILENT);
                }
                (self.running, self.process, self.broken) = (Some(running), number, None);
            }
            Err(_) => self.broke(NOT_STARTED),
        }
    }

    fn start(&mut self) -> std::io::Result<(u64, Running)> {
        self.processes += 1;
        let (number, words) = (self.processes, self.words.clone());
        let heard = move |said| {
            let _ = words.send(Word::Said(number, said));
        };
        let running = Running::start(&self.data.join("problems"), heard)?;
        Ok((number, running))
    }

    /// Has a process wait for the next file, or none if there will be no such.
    fn prepare(&mut self) {
        if !self.store.now().on && !self.asked {
            if let Some((_, spare)) = self.spare.take() {
                leave(spare);
            }
        } else if self.running.is_none() && self.spare.is_none() {
            // Without one it is started when it is needed, and if that does not work either it is told.
            self.spare = self.start().ok();
        }
    }

    /// About a preview that is there. If none is, that is not what the trigger thinks.
    fn go_on(&mut self, order: &Order) {
        match &mut self.running {
            Some(running) => {
                if !running.tell(order) {
                    self.broke(SILENT);
                }
            }
            None => self.forget_it(),
        }
    }

    fn said(&mut self, said: Option<Said>) {
        match said {
            Some(Said::Here(number)) => {
                if self.late.is_some_and(|(_, asked)| asked == Some(number)) {
                    // The file takes its time.
                    self.late = self.beside.is_some().then(soon);
                }
            }
            Some(Said::Left) => self.forget_it(),
            Some(Said::Empty(orders)) => {
                let is_done = |r: &Running| r.is_done(orders);
                // The next file beside the results is shown by this one.
                if self.beside.is_none() && self.running.as_ref().is_some_and(is_done) {
                    self.end();
                }
            }
            Some(Said::Beside(number, window)) => {
                if let Some(remote) = self.answered(number) {
                    remote.preview(number, window as u64);
                }
            }
            Some(Said::NotBeside(number, trouble)) => {
                if let Some(remote) = self.answered(number) {
                    // FinalTools ends a plug-in that says more than this.
                    let trouble = trouble.chars().filter(|c| !c.is_control());
                    remote.no_preview(number, &trouble.take(MAX_NOTICE).collect::<String>());
                }
            }
            Some(Said::Like(what, how)) => self.set(|s| {
                s.likings.insert(what, how);
                Ok(())
            }),
            None => self.broke(CRASHED),
        }
    }

    /// Of the file with this number something was heard. None if it is not wanted any more.
    fn answered(&mut self, number: u32) -> Option<&Remote> {
        let beside = self.beside.as_ref().filter(|b| b.number == number)?;
        self.late = None;
        Some(&beside.remote)
    }

    /// There is nothing beside the results any more, for this reason. The next file is tried again.
    fn lose(&mut self, says: Text) {
        if let Some(Beside { remote, number }) = self.beside.take() {
            remote.no_preview(number, &says);
            self.lost = Some((remote, number, says));
        }
    }

    /// The trigger is to know that there is no preview that follows the selection. The next Space opens one.
    fn forget_it(&self) {
        if let Some(trigger) = &self.trigger {
            trigger.forget();
        }
    }

    /// The windows are gone, though nobody closed them.
    fn broke(&mut self, says: Text) {
        self.lose(says);
        self.end();
        self.broken = Some(says);
        self.forget_it();
    }

    /// Ends the process, and has another one wait.
    fn end(&mut self) {
        self.dismiss();
        self.prepare();
    }

    fn dismiss(&mut self) {
        if let Some(running) = self.forget() {
            leave(running);
        }
    }

    fn forget(&mut self) -> Option<Running> {
        // No process has this number.
        self.process = 0;
        self.late = None;
        self.running.take()
    }
}

/// For [`Resident::late`].
fn soon() -> (Instant, Option<u64>) {
    (Instant::now() + LATE, None)
}

/// Ends it, and nobody waits for that.
fn leave(running: Running) {
    std::thread::spawn(|| running.dismiss().wait());
}

/// What the trigger found, as the windows know it.
fn subject(item: Item) -> Subject {
    Subject {
        what: match item.what {
            What::File => desk::What::File,
            What::Folder => desk::What::Folder,
            What::Other => desk::What::Other,
        },
        path: item.path,
        name: item.name,
        title: item.title,
        size: item.size,
        modified: item.modified,
        id: item.id,
    }
}

/// What FinalTools found, as the windows know it. What else there is to know of it is for the reader to find out: Windows may take
/// its time to say anything of a share or a file that is only online.
fn found(folder: bool, path: &[u16]) -> Subject {
    let path = OsString::from_wide(path);
    // A drive has no name.
    let name = Path::new(&path).file_name().unwrap_or(&path).to_owned();
    Subject {
        what: if folder {
            desk::What::Folder
        } else {
            desk::What::File
        },
        title: name.to_string_lossy().into_owned(),
        name,
        path: Some(path),
        size: None,
        modified: None,
        id: Vec::new(),
    }
}

/// Tells when the thread it is on ends, however that comes.
struct Last(u64, Sender<Word>);

impl Drop for Last {
    fn drop(&mut self) {
        let _ = self.1.send(Word::Broke(self.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_plugin_guest::core::protocol::{FileId, FromPlugin};
    use ft_plugin_guest::core::ui::{DroppedFile, Kind, Tree};
    use ft_plugin_guest::sent;

    use crate::shown::Deaf;

    struct Test {
        resident: Resident,
        folder: PathBuf,
        /// What the windows are told.
        orders: Deaf,
    }

    impl Test {
        /// With a preview that is there already, and no trigger.
        fn new() -> Test {
            let folder = crate::folder::create("resident");
            let mut resident = Resident::new(folder.clone(), channel().0);
            let (running, orders) = Running::deaf();
            (resident.running, resident.process, resident.processes) = (Some(running), 1, 1);
            // As most tests are about, and those of the page are not.
            resident.apart = |_| false;
            Test {
                resident,
                folder,
                orders,
            }
        }

        fn open(&mut self) -> Tree {
            self.resident
                .hear(Word::Open(Remote::default(), channel().0));
            tree()
        }

        fn event(&mut self, event: Event) -> Tree {
            self.resident.hear(Word::Event(event));
            tree()
        }

        fn click(&mut self, id: &str) -> Tree {
            self.event(Event::Clicked { id: id.into() })
        }

        fn write(&mut self, extension: &str) -> Tree {
            let id = panel::EXTENSION.to_string();
            let value = extension.to_string();
            self.event(Event::Submitted { id, value })
        }

        fn show(&mut self, item: Item, pressed: Option<u32>) {
            let from = From { window: 7, pressed };
            self.resident.hear(Word::Act(Act::Show(item, 3, from)));
        }

        fn beside(&mut self, file: Option<Shown>) {
            self.resident
                .hear(Word::Beside(Remote::default(), true, file));
        }

        fn said(&mut self, said: Option<Said>) {
            let number = self.resident.process;
            self.resident.hear(Word::Said(number, said));
        }
    }

    impl Drop for Test {
        fn drop(&mut self) {
            let spare = self.resident.spare.take().map(|(_, spare)| spare);
            for running in self.resident.running.take().into_iter().chain(spare) {
                running.dismiss().wait();
            }
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    fn file(number: u32, path: &str) -> Shown {
        Shown {
            number,
            folder: false,
            path: path.encode_utf16().collect(),
        }
    }

    /// What FinalTools was told of its files: the number, the window, and why there is none.
    fn told() -> Vec<(u32, u64, String)> {
        let all = sent().into_iter().filter_map(|(m, _)| match m {
            FromPlugin::Preview {
                number,
                window,
                trouble,
            } => Some((number, window, trouble)),
            _ => None,
        });
        all.collect()
    }

    /// The last one that was sent, which the host takes.
    fn tree() -> Tree {
        let trees = sent().into_iter().filter_map(|(m, _)| match m {
            FromPlugin::Ui { tree } => Some(tree),
            _ => None,
        });
        let tree = trees.collect::<Vec<_>>().pop().unwrap();
        assert_eq!(tree.check(), Ok(()));
        tree
    }

    fn says(tree: &Tree, id: &str) -> String {
        match tree.find(id).map(|n| &n.kind) {
            Some(Kind::Text { text, .. }) => text.clone(),
            _ => String::new(),
        }
    }

    fn item(what: What, name: &str) -> Item {
        Item {
            what,
            path: (what != What::Other).then(|| format!(r"C:\{name}").into()),
            name: name.into(),
            title: format!("title of {name}"),
            size: None,
            modified: None,
            spot: None,
            id: name.encode_utf16().collect(),
        }
    }

    #[test]
    fn what_is_set_is_told_to_the_windows_at_once() {
        let mut test = Test::new();
        test.open();
        test.write(".mp4");
        let Some(Order::Rules(rules)) = test.orders.next() else {
            panic!("the rules");
        };
        assert_eq!((rules.skip, rules.leave), (vec!["mp4".to_string()], false));
        let id = panel::LEAVE.to_string();
        test.event(Event::Switched { id, on: true });
        assert!(matches!(test.orders.next(), Some(Order::Rules(r)) if r.leave));
        test.said(Some(Said::Like("text.wrap".into(), 1)));
        assert!(matches!(test.orders.next(), Some(Order::Rules(r)) if r.likings["text.wrap"] == 1));
        let kept = Store::open(&test.folder);
        assert_eq!(kept.now(), test.resident.store.now());
        let remove = || Event::RowButton {
            list: panel::SKIP.into(),
            row: panel::row("mp4"),
            button: "remove".into(),
        };
        assert!(test.event(remove()).find(panel::SKIP).is_none());
        test.orders.next();
        // Once more, on a panel that was not drawn anew yet.
        test.event(remove());
        assert_eq!(test.resident.store.now().skip.len(), 0);
    }

    #[test]
    fn another_language_is_told_to_the_windows_and_the_panel_is_sent_again() {
        let mut test = Test::new();
        test.open();
        lang::with(lang::Lang::En, || {
            test.resident.hear(Word::Language);
            let tree = format!("{:?}", tree());
            assert!(!lang::has_chinese(&tree), "{tree}");
            let Some(Order::Rules(rules)) = test.orders.next() else {
                panic!("the rules");
            };
            assert_eq!(rules.language, Some(lang::Lang::En));
            test.resident.hear(Word::Language);
            assert!(test.orders.next().is_none(), "the same one is no news");
        });
    }

    /// The page as it is asked for.
    fn page(test: &mut Test) -> Page {
        let (done, page) = channel();
        test.resident.hear(Word::Page(done));
        let page = page.try_recv().unwrap();
        assert_eq!(page.check(0), Ok(()));
        page
    }

    fn turn(test: &mut Test, id: &str, value: Value) -> Result<(), String> {
        assert!(page(test).takes(id, &value), "{id}");
        let (done, set) = channel();
        test.resident.hear(Word::Set(id.into(), value, done));
        set.try_recv().unwrap()
    }

    #[test]
    fn the_page_sets_the_same_and_the_panel_only_says_where() {
        let mut test = Test::new();
        test.resident.apart = |_| true;
        let panel = test.open();
        assert!(panel.find(panel::ON).is_none() && panel.find("apart").is_some());
        test.resident.hear(Word::Sheet(Some(Remote::default())));
        turn(&mut test, panel::LEAVE, Value::On(true)).unwrap();
        assert!(matches!(test.orders.next(), Some(Order::Rules(r)) if r.leave));
        turn(&mut test, panel::EXTENSION, Value::Text(" .MP4 ".into())).unwrap();
        assert!(matches!(test.orders.next(), Some(Order::Rules(r)) if r.skip == ["mp4"]));
        let twice = turn(&mut test, panel::EXTENSION, Value::Text("mp4".into()));
        assert!(twice.unwrap_err().contains("已经在"));
        assert_eq!(test.resident.refused, None, "that is under the row there");
        assert_eq!(Store::open(&test.folder).now(), test.resident.store.now());
        turn(&mut test, &page::row("mp4"), Value::Pressed).unwrap();
        assert!(test.resident.store.now().skip.is_empty());
        test.orders.next();

        turn(&mut test, panel::ON, Value::On(false)).unwrap();
        assert!(says(&tree(), "off").contains("关着"));
        assert!(page(&mut test).row(panel::HOLD).unwrap().off);
        // What changes elsewhere is told, once.
        turn(&mut test, panel::ON, Value::On(true)).unwrap();
        page(&mut test);
        assert!(page(&mut test).row(panel::RETRY).is_none());
        test.resident.hear(Word::Act(Act::Works(false)));
        assert!(page(&mut test).row(panel::RETRY).is_some());
        test.resident.hear(Word::Act(Act::Works(false)));
    }

    #[test]
    fn what_is_not_taken_stays_in_the_field_with_the_reason() {
        let mut test = Test::new();
        test.open();
        let field = |tree: &Tree| match tree.find(panel::EXTENSION).map(|n| &n.kind) {
            Some(Kind::TextField { value, .. }) => value.clone(),
            _ => panic!("the field"),
        };
        let refused = test.write("a*b");
        assert!(says(&refused, "refused").contains('*'));
        assert_eq!(field(&refused), "a*b");
        let taken = test.write("ab");
        assert_eq!((says(&taken, "refused"), field(&taken)), Default::default());
        let id = panel::EXTENSION.to_string();
        let value = "x\u{7}y".to_string();
        assert_eq!(field(&test.event(Event::Changed { id, value })), "xy");
        test.click(panel::ADD);
        assert_eq!(test.resident.store.now().skip, ["ab", "xy"]);
    }

    #[test]
    fn the_process_ends_with_its_last_window_and_not_with_the_panel() {
        let mut test = Test::new();
        test.open();
        let name = std::ffi::OsString::from("a.txt");
        test.show(item(What::File, "a.txt"), Some(5));
        let Some(Order::Show {
            subject, window: 7, ..
        }) = test.orders.next()
        else {
            panic!("the file");
        };
        assert_eq!((subject.name, subject.what), (name, desk::What::File));
        test.resident.hear(Word::Close);
        assert!(test.resident.running.is_some());

        let file = DroppedFile {
            file: FileId(1),
            name: "b.txt".into(),
            size: 5,
            path: None,
        };
        let (id, files) = ("file".into(), vec![file]);
        test.resident
            .hear(Word::Event(Event::Dropped { id, files }));
        let Some(Order::Show {
            subject,
            window: 0,
            pressed: Some(_),
            ..
        }) = test.orders.next()
        else {
            panic!("the dropped file");
        };
        assert_eq!((subject.what, subject.size), (desk::What::Other, Some(5)));
        // Said before it was told of the last one.
        test.said(Some(Said::Empty(1)));
        assert!(test.resident.running.is_some());
        test.said(Some(Said::Empty(2)));
        assert!(test.resident.running.is_none());
        assert_eq!(test.resident.broken, None);
        // Nobody asked for a new one.
        test.show(item(What::File, "a.txt"), None);
        test.resident.hear(Word::Act(Act::Total(4)));
        assert!(test.resident.running.is_none());
    }

    #[test]
    fn a_process_waits_for_the_next_space_while_there_is_no_preview() {
        let mut test = Test::new();
        let waits = |test: &Test| test.resident.spare.as_ref().map(|(number, _)| *number);
        test.open();
        assert_eq!(waits(&test), None, "there is a preview");
        test.said(Some(Said::Empty(0)));
        let first = waits(&test).unwrap();
        test.show(item(What::File, "a.txt"), None);
        assert_eq!(waits(&test), Some(first), "nobody asked for one");
        // It is the one that shows the next file, and has heard of what is set first.
        test.show(item(What::File, "a.txt"), Some(5));
        assert_eq!((test.resident.process, waits(&test)), (first, None));
        assert!(test.resident.running.as_ref().unwrap().is_done(2));

        test.said(Some(Said::Empty(2)));
        let second = waits(&test).unwrap();
        assert_ne!(second, first);
        // What the first one says now is not about the second one.
        test.resident.hear(Word::Said(first, None));
        assert_eq!(waits(&test), Some(second));
        // One that does not stay is not started over and over, and nothing is broken.
        test.resident.hear(Word::Said(second, None));
        assert_eq!((waits(&test), test.resident.broken), (None, None));
        test.show(item(What::File, "a.txt"), Some(5));
        assert!(test.resident.running.is_some());

        // Nor is one used that is gone and was not heard of yet.
        test.said(Some(Said::Empty(2)));
        let gone = waits(&test).unwrap();
        test.resident.spare.as_mut().unwrap().1.kill();
        test.show(item(What::File, "a.txt"), Some(5));
        assert_ne!(test.resident.process, gone);
        test.resident.hear(Word::Said(gone, None));
        assert!(test.resident.running.as_mut().unwrap().is_there());
        assert_eq!(test.resident.broken, None);

        // Without Space nobody needs one.
        test.said(Some(Said::Empty(2)));
        assert!(waits(&test).is_some());
        let switch = |test: &mut Test, on| {
            let id = panel::ON.into();
            test.event(Event::Switched { id, on });
        };
        switch(&mut test, false);
        assert_eq!(waits(&test), None);
        switch(&mut test, true);
        assert!(waits(&test).is_some());
    }

    #[test]
    fn only_orders_that_fit_in_the_queue_count_towards_empty() {
        let mut test = Test::new();
        test.show(item(What::File, "a.txt"), Some(5));
        let follow = Order::Show {
            subject: subject(item(What::File, "b.txt")),
            total: 1,
            window: 7,
            spot: None,
            pressed: None,
        };
        assert!(!test.resident.running.as_mut().unwrap().tell(&follow));
        assert!(matches!(test.orders.next(), Some(Order::Show { .. })));
        test.resident.go_on(&follow);
        assert!(matches!(test.orders.next(), Some(Order::Show { .. })));
        test.said(Some(Said::Empty(1)));
        assert!(test.resident.running.is_some());
        test.said(Some(Said::Empty(2)));
        assert!(test.resident.running.is_none());
    }

    #[test]
    fn a_lost_trigger_cannot_leave_a_full_queue_following_forever() {
        let mut test = Test::new();
        test.show(item(What::File, "a.txt"), Some(5));
        test.resident.hear(Word::Broke(test.resident.triggers));
        assert!(test.resident.running.is_none());
        assert!(test.resident.broken.is_some());
    }

    #[test]
    fn windows_that_do_not_listen_are_ended_and_it_is_told() {
        let mut test = Test::new();
        test.open();
        test.show(item(What::File, "a.txt"), Some(5));
        let number = test.resident.process;
        test.show(item(What::File, "b.txt"), None);
        assert!(test.resident.running.is_none());
        assert!(says(&tree(), "broken").contains("没有响应"));
        // What it still says is not heard.
        test.resident.hear(Word::Said(number, Some(Said::Left)));
        assert!(sent().is_empty());

        let mut test = Test::new();
        test.open();
        test.said(None);
        assert!(says(&tree(), "broken").contains("意外结束"));
    }

    #[test]
    fn a_file_beside_the_results_is_named_by_its_path_alone() {
        let wide = |path: &str| path.encode_utf16().collect::<Vec<u16>>();
        let long = format!(r"C:\{}\文 件.PNG", ["a"; 300].join("\\"));
        for (folder, path, name) in [
            (false, wide(&long), "文 件.PNG"),
            (false, wide(r"\\server\share\a.b.txt"), "a.b.txt"),
            (true, wide(r"C:\Users\"), "Users"),
            (true, wide(r"D:\"), r"D:\"),
        ] {
            let subject = found(folder, &path);
            assert_eq!(subject.what == desk::What::Folder, folder);
            assert_eq!((&*subject.title, &subject.name), (name, &name.into()));
            assert_eq!(subject.path, Some(OsString::from_wide(&path)));
        }
        // Half of a character stands there alone: Windows takes that for a name.
        let odd = [0x43, 0x3A, 0x5C, 0xD83D, 0x61];
        let subject = found(false, &odd);
        assert_eq!(subject.name, OsString::from_wide(&odd[3..]));
        assert_eq!(subject.path, Some(OsString::from_wide(&odd)));
    }

    #[test]
    fn what_the_windows_say_of_a_file_beside_the_results_is_passed_on() {
        let mut test = Test::new();
        test.beside(Some(file(4, r"C:\a.txt")));
        let Some(Order::Beside {
            number: 4,
            dark: true,
            subject,
        }) = test.orders.next()
        else {
            panic!("the file");
        };
        assert_eq!(subject.name, "a.txt");
        test.said(Some(Said::Beside(4, 0x1_0A2C)));
        assert_eq!(told(), [(4, 0x1_0A2C, String::new())]);
        assert_eq!(test.resident.late, None, "it answered");

        test.beside(Some(file(5, r"C:\b.txt")));
        test.said(Some(Said::Beside(4, 1)));
        assert_eq!(told(), [], "of the one before");
        assert!(test.resident.late.is_some());
        // No more than FinalTools takes: it would end the plug-in.
        let long = "长\n".repeat(MAX_NOTICE + 1);
        test.said(Some(Said::NotBeside(5, long)));
        assert_eq!(told(), [(5, 0, "长".repeat(MAX_NOTICE))]);
        assert!(test.resident.running.is_some());

        test.orders.next();
        test.beside(None);
        assert!(matches!(test.orders.next(), Some(Order::BesideOver)));
        test.said(Some(Said::Beside(5, 1)));
        assert_eq!(told(), [], "none is wanted");
        // It is not told twice.
        test.beside(None);
        assert!(test.orders.next().is_none());
    }

    #[test]
    fn the_process_stays_for_what_is_beside_the_results_and_goes_with_it() {
        let mut test = Test::new();
        test.beside(Some(file(1, r"C:\a.txt")));
        // The last of File Explorer's previews is closed.
        test.said(Some(Said::Empty(1)));
        assert!(test.resident.running.is_some());
        test.orders.next();
        test.beside(None);
        test.said(Some(Said::Empty(1)));
        assert!(test.resident.running.is_some(), "said before that");
        test.said(Some(Said::Empty(2)));
        assert!(test.resident.running.is_none());
        assert_eq!((test.resident.late, test.resident.broken), (None, None));
        // The next one is shown by the one that waits.
        let (waits, _) = test.resident.spare.as_ref().unwrap();
        let waits = *waits;
        test.beside(Some(file(2, r"C:\b.txt")));
        assert_eq!(test.resident.process, waits);
        assert!(test.resident.running.as_ref().unwrap().is_done(2));
        assert_eq!(told(), []);
    }

    #[test]
    fn without_space_one_waits_once_a_file_was_beside_the_results() {
        let mut test = Test::new();
        test.said(Some(Said::Empty(0)));
        let id = panel::ON.to_string();
        test.open();
        test.event(Event::Switched { id, on: false });
        assert!(test.resident.spare.is_none());
        test.beside(Some(file(1, r"C:\a.txt")));
        assert!(test.resident.running.is_some());
        test.beside(None);
        // One order less if the file was not on its way yet.
        for orders in [2, 3] {
            test.said(Some(Said::Empty(orders)));
        }
        assert!(test.resident.running.is_none() && test.resident.spare.is_some());
    }

    #[test]
    fn a_preview_from_file_explorer_and_a_file_beside_the_results_are_in_one_process() {
        let mut test = Test::new();
        let process = test.resident.process;
        test.show(item(What::File, "a.txt"), Some(5));
        assert!(matches!(test.orders.next(), Some(Order::Show { .. })));
        test.beside(Some(file(1, r"C:\b.txt")));
        assert!(matches!(test.orders.next(), Some(Order::Beside { .. })));
        test.resident.hear(Word::Act(Act::Close));
        assert!(matches!(test.orders.next(), Some(Order::Close)));
        test.beside(None);
        assert!(matches!(test.orders.next(), Some(Order::BesideOver)));
        assert_eq!(test.resident.process, process);
        // There may be a preview that is pinned, so nothing has to come of that. It is asked, and that is all.
        test.resident.is_late();
        assert!(matches!(test.orders.next(), Some(Order::Ask(1))));
        test.said(Some(Said::Here(1)));
        assert_eq!(test.resident.late, None);
        assert_eq!(test.resident.process, process);
        test.said(Some(Said::Empty(5)));
        assert!(test.resident.running.is_none());
    }

    /// The answer to what was asked before the preview was over says nothing of how it lets go of the file.
    #[test]
    fn one_that_hangs_once_the_preview_is_over_is_found_out() {
        let mut test = Test::new();
        test.beside(Some(file(1, r"C:\a.txt")));
        test.orders.next();
        test.resident.is_late();
        assert!(matches!(test.orders.next(), Some(Order::Ask(1))));
        test.beside(None);
        test.said(Some(Said::Here(1)));
        assert!(matches!(test.resident.late, Some((_, None))));
        assert!(matches!(test.orders.next(), Some(Order::BesideOver)));
        test.resident.is_late();
        // Nor does it if it comes only when the process was asked again.
        test.said(Some(Said::Here(1)));
        assert!(matches!(test.resident.late, Some((_, Some(2)))));
        test.resident.is_late();
        assert!(test.resident.running.is_none(), "it says nothing more");
    }

    #[test]
    fn when_the_process_breaks_that_is_said_once_and_the_next_file_has_a_new_one() {
        let mut test = Test::new();
        test.beside(Some(file(1, r"C:\a.txt")));
        let first = test.resident.process;
        test.said(None);
        assert_eq!(told(), [(1, 0, CRASHED.to_string())]);
        assert!(test.resident.running.is_none(), "not for the same file");
        test.beside(None);
        assert_eq!(told(), []);

        test.beside(Some(file(2, r"C:\b.txt")));
        let second = test.resident.process;
        assert!(test.resident.running.is_some() && second != first);
        // It is asked over and over as long as the file takes, and then it hangs.
        for _ in 0..3 {
            assert!(matches!(test.resident.late, Some((_, None))));
            test.resident.is_late();
            assert!(matches!(test.resident.late, Some((_, Some(_)))));
            test.said(Some(Said::Here(test.resident.questions)));
        }
        assert_eq!(told(), []);
        test.resident.is_late();
        // Another file does not give it more time.
        test.beside(Some(file(3, r"C:\c.txt")));
        assert!(matches!(test.resident.late, Some((_, Some(_)))));
        test.resident.is_late();
        assert_eq!(told(), [(3, 0, SILENT.to_string())]);
        assert!(test.resident.running.is_none());
        test.resident
            .hear(Word::Said(second, Some(Said::Beside(3, 9))));
        assert_eq!(told(), [], "what it still says is not heard");

        // It is gone and nobody has heard so yet: the next file does not go with it.
        test.beside(Some(file(4, r"C:\d.txt")));
        let third = test.resident.process;
        test.resident.running.as_mut().unwrap().kill();
        test.beside(Some(file(5, r"C:\e.txt")));
        test.resident.hear(Word::Said(third, None));
        assert!(test.resident.process > third && test.resident.beside.is_some());
        assert_eq!(told(), []);

        // It does not even let go of the last one: it is ended, and FinalTools has nothing to hear of that.
        test.beside(None);
        test.resident.is_late();
        test.resident.is_late();
        assert!(test.resident.running.is_none());
        assert_eq!(told(), []);
    }

    #[test]
    fn a_process_that_takes_no_more_orders_is_replaced_for_either_of_the_two() {
        let mut test = Test::new();
        test.beside(Some(file(1, r"C:\a.txt")));
        test.show(item(What::File, "a.txt"), Some(5));
        assert_eq!(told(), [(1, 0, SILENT.to_string())]);
        assert!(test.resident.running.as_ref().unwrap().is_done(2));

        let mut test = Test::new();
        test.show(item(What::File, "a.txt"), Some(5));
        test.beside(Some(file(2, r"C:\b.txt")));
        assert_eq!(told(), []);
        assert!(test.resident.running.as_ref().unwrap().is_done(2));
        assert!(test.resident.beside.is_some());
    }

    #[test]
    fn it_says_that_no_key_is_heard_as_long_as_it_should_be() {
        let mut test = Test::new();
        assert!(test.open().find(panel::RETRY).is_none());
        test.resident.hear(Word::Act(Act::Works(false)));
        assert!(tree().find(panel::RETRY).is_some());
        let id = panel::ON.to_string();
        let off = test.event(Event::Switched { id, on: false });
        assert!(off.find(panel::RETRY).is_none());
        assert!(!Store::open(&test.folder).now().on, "it is kept");
        let id = panel::ON.to_string();
        test.event(Event::Switched { id, on: true });
        test.resident.hear(Word::Act(Act::Works(true)));
        assert!(tree().find(panel::RETRY).is_none());
        test.resident.hear(Word::Broke(test.resident.triggers));
        assert!(tree().find(panel::RETRY).is_some());
    }

    #[test]
    fn damaged_settings_are_told_of_once_and_on_the_panel_until_they_are_seen() {
        let mut test = Test::new();
        std::fs::write(test.folder.join("settings.json"), "{").unwrap();
        test.resident = Resident::new(test.folder.clone(), channel().0);
        let notices = || {
            let all = sent().into_iter();
            all.filter(|(m, _)| matches!(m, FromPlugin::Notify { .. }))
                .count()
        };
        test.resident.hear(Word::Way(Remote::default()));
        assert_eq!(notices(), 1);
        test.resident.hear(Word::Way(Remote::default()));
        assert_eq!(notices(), 0);
        assert!(test.open().find(panel::UNDERSTOOD).is_some());
        assert!(test.click(panel::UNDERSTOOD).find("trouble").is_none());
        assert_eq!(Store::open(&test.folder).trouble(), None);
    }

    #[test]
    fn why_something_does_not_work_is_said_in_the_other_language() {
        let mut test = Test::new();
        test.open();
        let refused = test.write("a*b");
        assert_eq!(says(&refused, "refused"), "扩展名里不能有 *");
        lang::with(lang::Lang::En, || {
            test.resident.hear(Word::Language);
            assert_eq!(says(&tree(), "refused"), "File extensions can’t contain *");
        });

        test.beside(Some(file(3, r"C:\a.txt")));
        test.said(None);
        assert_eq!(told(), [(3, 0, CRASHED.to_string())]);
        lang::with(lang::Lang::En, || {
            test.resident.hear(Word::Language);
            assert_eq!(told(), [(3, 0, CRASHED.to_string())]);
            assert!(!lang::has_chinese(&CRASHED));
        });
        test.beside(None);
        test.resident.hear(Word::Language);
        assert_eq!(told(), [], "nobody wants to know any more");
    }
}
