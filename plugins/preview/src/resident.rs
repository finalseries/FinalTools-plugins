//! The part that stays: hears what the trigger, the panel and the preview say, one after another on a thread of its own, and
//! has the preview show it. FinalTools never waits for it.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};

use explorer_trigger::{Act, Item, Options, Trigger, What};
use ft_plugin_guest::core::protocol::Level;
use ft_plugin_guest::core::ui::Event;
use ft_plugin_guest::core::wire;
use ft_plugin_guest::Remote;

use crate::panel::{self, Look, Shown};
use crate::settings::{Store, Trouble};
use crate::shown::{self, Order, Running, Seen};

/// Characters the field for an extension keeps. More are refused all the same.
const DRAFT: usize = 64;

pub(crate) enum Word {
    /// There is a way to the person now, without a panel.
    Way(Remote),
    /// Answered when the panel has something on it.
    Open(Remote, Sender<()>),
    Event(Event),
    Close,
    /// What the preview of this number says; None when it is gone.
    Preview(u64, Option<Seen>),
    Act(Act),
    /// The trigger of this number ended by itself.
    Broke(u64),
    /// Everything is to end. Answered when the preview has.
    End(Sender<()>),
}

/// The words are taken until [`Word::End`].
pub(crate) fn start(data: PathBuf) -> Sender<Word> {
    let (words, heard) = channel();
    let to = words.clone();
    std::thread::spawn(move || {
        let mut resident = Resident::new(data, to);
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
    draft: String,
    refused: Option<String>,
    running: Option<Running>,
    /// Counts the previews: only the last one is heard.
    process: u64,
    shown: Shown,
    /// What File Explorer has selected and the preview shows. None when it shows a file dropped on the panel.
    item: Option<Item>,
    skipped: bool,
    total: u32,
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
            draft: String::new(),
            refused: None,
            running: None,
            process: 0,
            shown: Shown::Nothing,
            item: None,
            skipped: false,
            total: 0,
        }
    }

    fn run(mut self, heard: &Receiver<Word>) {
        while let Ok(word) = heard.recv() {
            if let Word::End(done) = word {
                if let Some(running) = self.forget() {
                    running.end();
                }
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
            Word::Close => {
                self.panel = None;
                // One of File Explorer's stays: it has nothing to do with the panel.
                if self.item.is_none() {
                    self.close();
                }
            }
            Word::Event(event) => self.event(event),
            Word::Preview(number, said) => {
                if number != self.process {
                    return;
                }
                match said {
                    Some(seen) => self.shown = Shown::Seen(seen),
                    None => self.broke("预览意外结束了，请重新选择文件"),
                }
            }
            Word::Act(act) => self.act(act),
            Word::Broke(number) => {
                if number != self.triggers {
                    return;
                }
                (self.trigger, self.works) = (None, false);
                if self.item.is_some() {
                    self.close();
                }
            }
            Word::End(_) => {}
        }
        self.draw();
    }

    fn draw(&self) {
        let Some(remote) = &self.panel else {
            return;
        };
        remote.ui(panel::of(&Look {
            settings: self.store.now(),
            trouble: self.store.trouble(),
            works: self.works,
            draft: &self.draft,
            refused: self.refused.as_deref(),
            shown: &self.shown,
            total: self.total,
            process: self.process,
        }));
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
                if let Some(trigger) = &self.trigger {
                    trigger.forget();
                }
                (self.item, self.skipped, self.total) = (None, false, 0);
                let item = Order::Item {
                    name: file.name,
                    size: Some(file.size),
                    modified: None,
                };
                self.show(match file.path {
                    Some(path) => shown::file(path.as_ref()),
                    None => wire::encode(&item, &[]),
                });
            }
            Event::Clicked { id } => self.click(&id),
            Event::Switched { id, on } => self.set(|s| {
                match id.as_str() {
                    panel::ON => s.on = on,
                    panel::HOLD => s.hold = on,
                    _ => {}
                }
                Ok(())
            }),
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
            _ => {
                if let Some((process, order)) = panel::pressed(id) {
                    // One of a process before this one says nothing about what this one shows.
                    if process == self.process {
                        self.press(&order);
                    }
                }
            }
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
        self.refused = self.store.change(how).err();
        self.apply();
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
        if self
            .item
            .as_ref()
            .is_some_and(|i| self.skips(i) != self.skipped)
        {
            self.show_item();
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
            Act::Show(item, total) => {
                (self.item, self.total) = (Some(item), total);
                self.show_item();
            }
            // What was said of an item before a file was dropped on the panel.
            _ if self.item.is_none() => {}
            Act::Total(total) => self.total = total,
            Act::Close => self.close(),
        }
    }

    fn skips(&self, item: &Item) -> bool {
        item.what == What::File && self.store.now().skips(&item.name)
    }

    fn show_item(&mut self) {
        let Some(item) = self.item.take() else {
            return;
        };
        self.skipped = self.skips(&item);
        self.show(match &item.path {
            Some(_) if self.skipped => {
                let name = item.name.to_string_lossy().into_owned();
                wire::encode(&Order::Skipped(name), &[])
            }
            Some(path) => shown::file(path),
            None => {
                let order = Order::Item {
                    name: item.title.clone(),
                    size: item.size,
                    modified: item.modified,
                };
                wire::encode(&order, &[])
            }
        });
        self.item = Some(item);
    }

    /// In the preview there is, or one that is started for it.
    fn show(&mut self, mut frame: Vec<u8>) {
        if let Some(running) = &self.running {
            frame = match running.tell(frame) {
                Ok(()) => return,
                Err(frame) => frame,
            };
        }
        self.end();
        let (number, words) = (self.process, self.words.clone());
        let heard = move |said| {
            let _ = words.send(Word::Preview(number, said));
        };
        match Running::start(&self.data.join("problems"), heard) {
            Ok(running) => {
                let _ = running.tell(frame);
                self.running = Some(running);
            }
            Err(_) => self.broke("预览没有启动，请再试一次"),
        }
    }

    /// A button of what is shown.
    fn press(&mut self, order: &Order) {
        let Some(running) = &self.running else {
            return;
        };
        if running.tell(wire::encode(order, &[])).is_err() {
            // Another one would not know what the button is about.
            self.broke("预览没有响应，请重新选择文件");
        }
    }

    /// There is no preview, though nobody closed it. The next Space opens one.
    fn broke(&mut self, says: &'static str) {
        self.close();
        self.shown = Shown::Says(says);
        if let Some(trigger) = &self.trigger {
            trigger.forget();
        }
    }

    fn close(&mut self) {
        self.end();
        (self.item, self.skipped, self.total) = (None, false, 0);
        self.shown = Shown::Nothing;
    }

    /// Ends the process, and nobody waits for that.
    fn end(&mut self) {
        if let Some(running) = self.forget() {
            std::thread::spawn(|| running.end());
        }
    }

    fn forget(&mut self) -> Option<Running> {
        self.process += 1;
        self.running.take()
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

    struct Test {
        resident: Resident,
        folder: PathBuf,
        /// What the preview is told.
        orders: Receiver<Vec<u8>>,
    }

    impl Test {
        /// With a preview that is there already, and no trigger.
        fn new() -> Test {
            let named = |n| format!("preview-resident-{}-{n}", std::process::id());
            let mut folders = (0..).map(|n| std::env::temp_dir().join(named(n)));
            let folder = folders.find(|f| std::fs::create_dir(f).is_ok()).unwrap();
            let mut resident = Resident::new(folder.clone(), channel().0);
            let (running, orders) = Running::deaf();
            resident.running = Some(running);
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

        fn show(&mut self, item: Item, total: u32) -> Order {
            self.resident.hear(Word::Act(Act::Show(item, total)));
            self.order().unwrap()
        }

        fn order(&self) -> Option<Order> {
            let frame = self.orders.try_recv().ok()?;
            Some(wire::decode::<Order>(&frame).unwrap().0)
        }
    }

    impl Drop for Test {
        fn drop(&mut self) {
            if let Some(running) = self.resident.running.take() {
                running.end();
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
            id: name.encode_utf16().collect(),
        }
    }

    #[test]
    fn a_skipped_kind_is_a_card_from_when_it_is_set_until_it_is_not() {
        let mut test = Test::new();
        test.open();
        assert_eq!(test.show(item(What::File, "a.MP4"), 1), Order::File);
        test.write(".mp4");
        assert_eq!(test.order(), Some(Order::Skipped("a.MP4".into())));
        test.write("zip");
        assert_eq!(test.order(), None, "that has nothing to do with it");
        // Not a folder of such a name, nor what is on no disk.
        assert_eq!(test.show(item(What::Folder, "d.zip"), 1), Order::File);
        let other = Order::Item {
            name: "title of x.zip".into(),
            size: None,
            modified: None,
        };
        assert_eq!(test.show(item(What::Other, "x.zip"), 1), other);
        let skipped = Order::Skipped("b.tar.zip".into());
        assert_eq!(test.show(item(What::File, "b.tar.zip"), 1), skipped);
        let remove = |extension: &str| Event::RowButton {
            list: panel::SKIP.into(),
            row: panel::row(extension),
            button: "remove".into(),
        };
        let left = test.event(remove("zip"));
        assert_eq!(test.order(), Some(Order::File));
        let Some(Kind::List { rows }) = left.find(panel::SKIP).map(|n| &n.kind) else {
            panic!("the list");
        };
        assert_eq!(rows.len(), 1);
        // Once more, on a panel that was not drawn anew yet.
        test.event(remove("zip"));
        assert_eq!(test.resident.store.now().skip, ["mp4"]);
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
    fn a_preview_from_file_explorer_outlives_the_panel_and_a_dropped_one_does_not() {
        let mut test = Test::new();
        test.open();
        test.show(item(What::File, "a.txt"), 3);
        let number = test.resident.process;
        let seen = Seen {
            name: "a.txt".into(),
            ..Seen::default()
        };
        test.resident.hear(Word::Preview(number, Some(seen)));
        assert!(says(&tree(), "total").contains('3'));
        test.resident.hear(Word::Act(Act::Total(4)));
        assert!(says(&tree(), "total").contains('4'));
        assert_eq!(test.order(), None, "it is not shown again");
        test.resident.hear(Word::Close);
        assert!(test.resident.running.is_some());
        assert_eq!(says(&test.open(), "name"), "a.txt", "it is there still");

        let file = DroppedFile {
            file: FileId(1),
            name: "b.txt".into(),
            size: 5,
            path: None,
        };
        let (id, files) = ("file".into(), vec![file]);
        let dropped = test.event(Event::Dropped { id, files });
        assert_eq!(says(&dropped, "total"), "");
        assert!(matches!(
            test.order(),
            Some(Order::Item { size: Some(5), .. })
        ));
        // Said before the trigger knew of it.
        test.resident.hear(Word::Act(Act::Close));
        assert!(test.resident.running.is_some());
        test.resident.hear(Word::Close);
        assert!(test.resident.running.is_none());
    }

    #[test]
    fn a_preview_that_does_not_listen_is_ended_and_its_buttons_with_it() {
        let mut test = Test::new();
        test.open();
        let number = test.resident.process;
        let button = format!("reload.{number}.1");
        test.click(&button);
        assert!(test.resident.running.is_some(), "it was told");
        let after = test.click(&button);
        assert!(test.resident.running.is_none());
        assert!(says(&after, "says").contains("没有响应"));
        // What it still says is not heard.
        test.resident
            .hear(Word::Preview(number, Some(Seen::default())));
        assert!(sent().is_empty());
        assert!(says(&test.click(&button), "says").contains("没有响应"));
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
