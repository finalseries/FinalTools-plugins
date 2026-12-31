//! The part that stays: hears what the trigger, the panel and the windows say, one after another on a thread of its own, and
//! has the windows show it. FinalTools never waits for it.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};

use explorer_trigger::{Act, From, Item, Options, Trigger, What};
use ft_plugin_guest::core::protocol::Level;
use ft_plugin_guest::core::settings::{Page, Value};
use ft_plugin_guest::core::ui::Event;
use ft_plugin_guest::Remote;
use preview_window::desk::{self, Rules, Subject};
use preview_window::Order;

use crate::page;
use crate::panel::{self, Look};
use crate::settings::{Store, Trouble};
use crate::shown::{Leaving, Running, Said};

/// Characters the field for an extension keeps. More are refused all the same.
const DRAFT: usize = 64;

pub(crate) enum Word {
    /// There is a way to the person now, without a panel.
    Way(Remote),
    /// Answered when the panel has something on it.
    Open(Remote, Sender<()>),
    Event(Event),
    Close,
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
    refused: Option<String>,
    running: Option<Running>,
    /// The number of that process. Of the others only is heard when the one that waits is gone.
    process: u64,
    /// Started and waiting for the first file, as Windows may take longer to start one than a person who pressed Space waits.
    /// It has seen no file. There is none while there is a preview, or while Space does nothing.
    spare: Option<(u64, Running)>,
    /// Counts the processes with the windows.
    processes: u64,
    /// What the windows go by.
    rules: Rules,
    /// The windows are gone though nobody closed them, for this reason.
    broken: Option<&'static str>,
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
            rules: Rules::default(),
            broken: None,
        }
    }

    fn run(mut self, heard: &Receiver<Word>) {
        while let Ok(word) = heard.recv() {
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
                let page = page::of(&self.now(true));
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

    fn now(&self, apart: bool) -> Look<'_> {
        Look {
            settings: self.store.now(),
            trouble: self.store.trouble(),
            works: self.works,
            draft: &self.draft,
            refused: self.refused.as_deref(),
            broken: self.broken,
            apart,
        }
    }

    fn draw(&mut self) {
        self.draw_panel();
        if self.sheet.is_some() {
            let page = page::of(&self.now(true));
            if let Some((remote, shown)) = self.sheet.as_mut().filter(|(_, s)| *s != page) {
                remote.settings(page.clone());
                *shown = page;
            }
        }
    }

    fn draw_panel(&self) {
        if let Some(remote) = &self.panel {
            remote.ui(panel::of(&self.now((self.apart)(remote))));
        }
    }

    /// Sets a row of the page.
    fn turn(&mut self, id: &str, value: Value) -> Result<(), String> {
        match (id, value) {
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
        }
    }

    /// Says once that the settings are not what they were, whether anybody opens the panel or not.
    fn warn(&mut self, remote: &Remote) {
        let what = match self.store.trouble() {
            Some(Trouble::Damaged(_)) => {
                "文件预览的设置已损坏，现在使用默认设置。原来的内容已保留，打开面板查看。"
            }
            Some(Trouble::Unread) => "文件预览的设置文件打不开，现在使用默认设置。",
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

    fn set(&mut self, how: impl FnOnce(&mut crate::settings::Settings) -> Result<(), String>) {
        self.refused = self.change(how).err();
    }

    fn change(
        &mut self,
        how: impl FnOnce(&mut crate::settings::Settings) -> Result<(), String>,
    ) -> Result<(), String> {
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
        };
        if self.rules == rules {
            return;
        }
        self.rules = rules;
        let order = Order::Rules(self.rules.clone());
        if self.running.as_mut().is_some_and(|r| !r.tell(&order)) {
            self.broke("预览没有响应，请重新选择文件");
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
        if self.running.as_mut().is_some_and(|r| r.tell(order)) {
            self.broken = None;
            return;
        }
        // Of a process that does not listen, or of none: only who asks for a preview gets one.
        let asked = matches!(
            order,
            Order::Show {
                pressed: Some(_),
                ..
            }
        );
        if !asked {
            return self.go_on(order);
        }
        self.dismiss();
        // One that has just gone, which is not heard of yet, would show nothing.
        let spare = self.spare.take();
        let spare = spare.and_then(|(n, mut spare)| spare.is_there().then_some((n, spare)));
        match spare.map_or_else(|| self.start(), Ok) {
            Ok((number, mut running)) => {
                if !running.tell(&Order::Rules(self.rules.clone())) || !running.tell(order) {
                    leave(running);
                    return self.broke("预览没有响应，请重新选择文件");
                }
                (self.running, self.process, self.broken) = (Some(running), number, None);
            }
            Err(_) => self.broke("预览没有启动，请再试一次"),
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

    /// Has a process wait for the next Space, or none if there will be no such.
    fn prepare(&mut self) {
        if !self.store.now().on {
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
                    self.broke("预览没有响应，请重新选择文件");
                }
            }
            None => self.forget_it(),
        }
    }

    fn said(&mut self, said: Option<Said>) {
        match said {
            Some(Said::Left) => self.forget_it(),
            Some(Said::Empty(orders)) => {
                if self.running.as_ref().is_some_and(|r| r.is_done(orders)) {
                    self.end();
                }
            }
            Some(Said::Like(what, how)) => self.set(|s| {
                s.likings.insert(what, how);
                Ok(())
            }),
            None => self.broke("预览意外结束了，请重新选择文件"),
        }
    }

    /// The trigger is to know that there is no preview that follows the selection. The next Space opens one.
    fn forget_it(&self) {
        if let Some(trigger) = &self.trigger {
            trigger.forget();
        }
    }

    /// The windows are gone, though nobody closed them.
    fn broke(&mut self, says: &'static str) {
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
        self.running.take()
    }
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
}
