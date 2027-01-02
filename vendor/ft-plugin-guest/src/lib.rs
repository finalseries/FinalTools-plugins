//! What a plug-in is written with (`docs/08-plugins/native.md`, section 3). It is a Windows program whose `main` is [`run`]
//! with a type that implements [`Plugin`]: this crate reads what FinalTools says, hands it over one message at a time, and
//! gives the way back, [`Host`], or [`Remote`] for a thread. Beside that the program is the author's own: its threads, its
//! windows, its files.
//!
//! In a test there is no FinalTools. [`deliver`] hands a message over and [`sent`] gives what came back.

use std::ops::Deref;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use ft_plugin_core::moving::{Around, Frames};
use ft_plugin_core::process::AskFrom;
use ft_plugin_core::protocol::{Answer, FileId, FromPlugin, Gauge, Level, RecordOutcome, RequestId, ToPlugin, MAX_ANSWER, MAX_ANSWER_ENTER, MAX_ANSWER_TITLE, MAX_PASTE};
use ft_plugin_core::settings::{Page, Trouble, Value};
use ft_plugin_core::strip::{Act, Strip};
use ft_plugin_core::ui::Tree;
use ft_plugin_core::wire;

pub use ft_plugin_core as core;

#[cfg(windows)]
mod process;
#[cfg(windows)]
pub use process::{outlive, run};

/// What a plug-in does with each message. One instance lives as long as the process, through every `Open` and `Close` of
/// its panel.
pub trait Plugin: Default {
    /// `payload` is the frame's payload: the record with an `Open` that has one, a file's bytes after a `Read`, an HTTP
    /// body after an `Http`, what a tool gave after a `Tool`, the pass after a `Pass`, empty otherwise.
    fn handle(&mut self, message: ToPlugin, payload: &[u8], host: &mut Host);

    /// The process runs, and nothing was asked of it yet: for a background plug-in FinalTools may just have started. The time
    /// for the first [`Remote::gauges`] and the first [`Remote::strip`].
    fn started(&mut self, _host: &mut Host) {}

    /// The person changed the theme. For a plug-in with a window of its own; a panel's colours are the host's.
    fn theme(&mut self, _dark: bool, _host: &mut Host) {}

    /// The person changed the language of the interface to this one ([`Remote::language`]). What is open and has texts of the plug-in's
    /// own, its panel or its settings, is sent again in it.
    fn language(&mut self, _language: &str, _host: &mut Host) {}

    /// The input window came up with this plug-in's gauges ([`Remote::gauges`]) or its strip ([`Remote::strip`]). What they show may be old by now:
    /// a thread sees to that, and sends them again.
    fn shown(&mut self, _host: &mut Host) {}

    /// The person did this on the plug-in's strip ([`Remote::strip`]). What it changes is sent with the next strip.
    fn strip(&mut self, _act: Act, _host: &mut Host) {}

    /// The person has this file selected among the results of the input window, and [`Remote::preview`] says when a window of the
    /// plug-in's shows it. None: nothing is to be seen there any more, and what was is stopped and let go of. They type on
    /// meanwhile: the window never takes the keyboard, and nothing in it makes a sound by itself. Returns at once; what takes
    /// time is a thread's. For a plug-in whose manifest says `previews`.
    fn preview(&mut self, _file: Option<Shown>, _host: &mut Host) {}

    /// What the plug-in, whose manifest has `answers`, has to say to `text`, which the person brought along, typed or typed after its
    /// keyword. The answer goes back with [`Remote::answer`] under the same number, once: at once, for the list waits for it no
    /// longer than a blink, or from a thread, after which it still comes up. The newest question is the one that counts. The process may
    /// have been started for this, and no panel opens: what is kept for the plug-in it has not been told yet.
    fn ask(&mut self, ask: u32, _text: &str, _from: AskFrom, host: &mut Host) {
        host.answer(ask, None);
    }

    /// The person is about to remove the plug-in, whose manifest has a `removal`. The process was started for this and no panel
    /// opens: a window of the plug-in's own says what stays behind and asks what there is to ask, and [`Remote::removal`] tells
    /// what came of it. Returns once that window is on its way: it lives on a thread of its own, and nobody hurries the person.
    fn removing(&mut self, host: &mut Host) {
        host.removal(true);
    }

    /// Whether the plug-in, whose manifest has `may_stay`, is kept running from now on ([`Remote::stays`]): the person said so in
    /// 我的扩展, or this is what came of [`Remote::stay`]. One that is not kept, and has no window up, is told to end as well.
    fn stays(&mut self, _on: bool, _host: &mut Host) {}

    /// The plug-in's settings as they are now, for 我的扩展. Asked for when the person opens them and after each
    /// [`Plugin::changed`]. For a plug-in whose manifest says `settings`.
    fn settings(&mut self, _host: &mut Host) -> Page {
        Page::new()
    }

    /// The person set row `id`. What it changes is kept, and in use, when this returns: the page is asked for again then. An
    /// error is what they are told under that row, in a sentence that says what to do. What takes long is a thread's: the row
    /// says that it is busy, and [`Remote::settings`] when it no longer is.
    fn changed(&mut self, _id: &str, _value: Value, _host: &mut Host) -> Result<(), String> {
        Ok(())
    }

    /// The person opens the settings: before [`Plugin::settings`], with what FinalTools keeps for the plug-in, as an `Open` has it
    /// (`record` and the bytes). A process started for the settings alone knows nothing before this.
    fn settings_open(&mut self, _record: Option<RecordOutcome>, _bytes: &[u8], _host: &mut Host) {}

    /// The person looks at the settings no more.
    fn settings_closed(&mut self, _host: &mut Host) {}

    /// The process ends when this returns, and soon in any case.
    fn quit(&mut self, _host: &mut Host) {}
}

/// A file, or a folder, to show beside the results ([`Plugin::preview`]).
#[derive(Clone, PartialEq, Eq)]
pub struct Shown {
    /// What [`Remote::preview`] is to name.
    pub number: u32,
    pub folder: bool,
    /// The full path in UTF-16, as Windows has it: a name need not be text.
    pub path: Vec<u16>,
}

/// Without the path, which no log is to have.
impl std::fmt::Debug for Shown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Shown({}, {}, {} units)", self.number, self.folder, self.path.len())
    }
}

/// The plug-in's way back to the host while it handles a message: everything a [`Remote`] does.
#[derive(Debug, Default)]
pub struct Host {
    remote: Remote,
}

impl Host {
    /// The way back for a thread of the plug-in's own, good as long as the process. What it sends with no panel open is
    /// dropped, but for a notice. What it sends once the plug-in is handling the next `Open` is that panel's, so a thread
    /// that worked for the one before is to stop at its `Close`.
    pub fn remote(&self) -> Remote {
        self.remote.clone()
    }
}

impl Deref for Host {
    type Target = Remote;

    fn deref(&self) -> &Remote {
        &self.remote
    }
}

/// A picture of the plug-in's own that moves: the frames side by side in one PNG, and another for the dark theme or nothing.
#[derive(Clone, Copy, Debug)]
pub struct Moving<'a> {
    pub light: &'a [u8],
    pub dark: &'a [u8],
    pub frames: Frames,
}

/// The way back to the host: every method that sends, sends one frame.
#[derive(Clone, Debug)]
pub struct Remote {
    way: Way,
    /// Which time the settings are open, and one: 0 while they are not.
    settings: Arc<AtomicU64>,
}

impl Default for Remote {
    fn default() -> Remote {
        Remote { way: Way::default(), settings: SETTINGS.with(Arc::clone) }
    }
}

#[derive(Clone, Debug)]
enum Way {
    #[cfg(windows)]
    Process(Arc<process::Link>),
    /// To [`sent`] on the thread this was made on, from whichever thread sends.
    Test(Arc<Outbox>),
}

type Outbox = Mutex<Vec<Vec<u8>>>;

impl Default for Way {
    fn default() -> Way {
        Way::Test(OUTBOX.with(Arc::clone))
    }
}

impl Remote {
    pub fn send(&self, message: &FromPlugin, payload: &[u8]) {
        match &self.way {
            #[cfg(windows)]
            Way::Process(link) => link.send(&wire::encode(message, &[]), payload),
            Way::Test(outbox) => {
                let frame = wire::encode(message, payload);
                outbox.lock().unwrap_or_else(PoisonError::into_inner).push(frame);
            }
        }
    }

    /// The whole interface, replacing the one before.
    pub fn ui(&self, tree: Tree) {
        self.send(&FromPlugin::Ui { tree }, &[]);
    }

    pub fn notify(&self, text: &str, level: Level) {
        self.send(&FromPlugin::Notify { text: text.to_string(), level }, &[]);
    }

    /// 打开所在文件夹 for a file this plug-in wrote, by the number `Written` gave. Only while handling an event, once
    /// for each: the host passes over any other.
    pub fn reveal(&self, file: FileId) {
        self.send(&FromPlugin::Reveal { file }, &[]);
    }

    /// Keeps `record` for this plug-in's next `Open`, replacing the one before; empty forgets it. Answered with
    /// `Failed` when `Open` carried no `record`.
    pub fn save(&self, request: RequestId, record: &[u8]) {
        self.send(&FromPlugin::Save { request }, record);
    }

    /// What the plug-in shows at the end of the input row, replacing what it showed before: each with its icon, a PNG
    /// with something to spare for a 200 % screen, 48 pixels wide, whose length is filled in here. Passed over by a
    /// FinalTools from before there were any.
    pub fn gauges(&self, gauges: &[(&[u8], Gauge)]) {
        self.moving_gauges(&gauges.iter().map(|(icon, gauge)| (*icon, gauge.clone(), None)).collect::<Vec<_>>());
    }

    /// As [`Remote::gauges`], and around each a picture of the plug-in's own, if it has one ([`Gauge::moving`], whose lengths are
    /// filled in here). A FinalTools that does not take it shows the gauge's glow or halo.
    pub fn moving_gauges(&self, gauges: &[(&[u8], Gauge, Option<Moving>)]) {
        #[cfg(windows)]
        if self.link().is_some_and(|l| !l.takes_gauges()) {
            return;
        }
        let takes = self.takes_moving();
        let mut payload = Vec::new();
        let gauges = gauges.iter().map(|(icon, gauge, moving)| {
            let moving = moving.filter(|_| takes);
            payload.extend_from_slice(icon);
            moving.iter().flat_map(|m| [m.light, m.dark]).for_each(|part| payload.extend_from_slice(part));
            let around = moving.map(|m| Around { light: m.light.len() as u32, dark: m.dark.len() as u32, frames: m.frames });
            Gauge { icon: icon.len() as u32, moving: around, ..gauge.clone() }
        });
        let message = FromPlugin::Gauges { gauges: gauges.collect() };
        self.send(&message, &payload);
    }

    /// When false send the older fields instead, if the host takes them.
    pub fn takes_blocks(&self) -> bool {
        #[cfg(windows)]
        return self.link().is_none_or(|l| l.takes_blocks());
        #[cfg(not(windows))]
        true
    }

    /// Whether this FinalTools shows what stands over a gauge ([`Gauge::others`]) and the small cards of dials
    /// ([`ft_plugin_core::ui::Kind::Dials`]). One from before them shows neither, so what is in them has to be somewhere else there.
    pub fn takes_stacks(&self) -> bool {
        #[cfg(windows)]
        return self.link().is_none_or(|l| l.takes_stacks());
        #[cfg(not(windows))]
        true
    }

    /// Whether this FinalTools takes six gauges ([`Remote::gauges`]) and three rings around an icon, in the input row and in dials.
    /// One from before takes five and two, and ends the plug-in for more.
    pub fn takes_six(&self) -> bool {
        #[cfg(windows)]
        return self.link().is_none_or(|l| l.takes_six());
        #[cfg(not(windows))]
        true
    }

    /// Whether this FinalTools shows the plug-in's settings in 我的扩展 ([`Plugin::settings`]). One from before it does not: there
    /// they belong in the panel, and here they do not.
    pub fn takes_settings(&self) -> bool {
        #[cfg(windows)]
        return self.link().is_none_or(|l| l.takes_settings());
        #[cfg(not(windows))]
        true
    }

    /// Whether this FinalTools plays a picture of the plug-in's own ([`Remote::moving_gauges`], [`ft_plugin_core::blocks::Kind::Moving`],
    /// [`ft_plugin_core::settings::Look::Moving`]). One from before it leaves it out, so what it says has to be somewhere else there.
    pub fn takes_moving(&self) -> bool {
        #[cfg(windows)]
        return self.link().is_none_or(|l| l.takes_moving());
        #[cfg(not(windows))]
        true
    }

    /// Whether FinalTools draws [`ft_plugin_core::ui::Kind::Rings`]. One that does not would show a line in their place.
    /// It also takes an action whose shortcut is [`ft_plugin_core::ui::ESC`], for which an older one would end the plug-in.
    pub fn takes_rings(&self) -> bool {
        #[cfg(windows)]
        return self.link().is_none_or(|l| l.takes_rings());
        #[cfg(not(windows))]
        true
    }

    /// Whether FinalTools draws [`ft_plugin_core::ui::Kind::Switches`]. One that does not would show a line in their place.
    pub fn takes_switches(&self) -> bool {
        #[cfg(windows)]
        return self.link().is_none_or(|l| l.takes_switches());
        #[cfg(not(windows))]
        true
    }

    /// Whether FinalTools puts the `action` of a [`ft_plugin_core::ui::Kind::Window`] on the bar under it. One that does not shows the
    /// window alone.
    pub fn takes_bar(&self) -> bool {
        #[cfg(windows)]
        return self.link().is_none_or(|l| l.takes_bar());
        #[cfg(not(windows))]
        true
    }

    /// Whether this FinalTools asks the plug-in while the person types ([`Plugin::ask`]). One from before it does not: there only
    /// its panel answers.
    pub fn takes_answers(&self) -> bool {
        #[cfg(windows)]
        return self.link().is_none_or(|l| l.takes_answers());
        #[cfg(not(windows))]
        true
    }

    /// Whether this FinalTools pastes a text where the person was ([`Remote::paste`]) and draws
    /// [`ft_plugin_core::ui::TextStyle::Display`]. One from before it does neither, and ends the plug-in for a tree with that style.
    pub fn takes_paste(&self) -> bool {
        #[cfg(windows)]
        return self.link().is_none_or(|l| l.takes_paste());
        #[cfg(not(windows))]
        true
    }

    /// The answer to the [`Plugin::ask`] of this number, or that there is nothing to say. Each of its texts is made one line and cut
    /// to what a row holds; one without a title is as none.
    pub fn answer(&self, ask: u32, answer: Option<Answer>) {
        if self.takes_answers() {
            self.send(&FromPlugin::Answer { ask, answer: answer.and_then(tidy) }, &[]);
        }
    }

    /// Puts `text` where the person was before they called FinalTools, whose window goes, and on the clipboard. Only while handling an
    /// event, once for each: the host passes over any other. Does nothing where [`Remote::takes_paste`] is false, without a text, and
    /// with one of more than [`MAX_PASTE`] bytes or with a NUL, where the clipboard's text ends: half of it would be worse than none.
    pub fn paste(&self, text: &str) {
        if self.takes_paste() && (1..=MAX_PASTE).contains(&text.len()) && !text.contains('\0') {
            self.send(&FromPlugin::Paste, text.as_bytes());
        }
    }

    /// The settings as they are now, whole, from a thread that did what took long or saw something change. Passed over while
    /// the person does not look at them.
    pub fn settings(&self, mut page: Page) {
        let Some(session) = self.settings.load(Ordering::Acquire).checked_sub(1).and_then(|s| u32::try_from(s).ok()) else { return };
        let pictures = std::mem::take(&mut page.pictures);
        page.images = pictures.iter().map(|p| p.len() as u32).collect();
        self.send(&FromPlugin::Settings { session, page: Box::new(page) }, &pictures.concat());
    }

    /// Image indices refer to this slice, in order.
    pub fn blocks(&self, mut layout: ft_plugin_core::blocks::Layout, images: &[&[u8]]) {
        if !self.takes_blocks() {
            return;
        }
        layout.images = images.iter().map(|b| b.len() as u32).collect();
        self.strip(Some((&images.concat(), Strip { layout: Some(Box::new(layout)), ..Strip::default() })));
    }

    /// Whether this FinalTools shows a strip ([`Remote::strip`]): one from before there were any does not, and nothing has to be
    /// kept ready for it.
    pub fn takes_strip(&self) -> bool {
        #[cfg(windows)]
        return self.link().is_none_or(|l| l.takes_strip());
        #[cfg(not(windows))]
        true
    }

    /// What the plug-in shows over the input window, replacing what it showed before, with its picture (PNG or JPEG, 104 pixels
    /// wide for a 200 % screen) or none, whose length is filled in here; `None` takes the strip away. Passed over by a FinalTools
    /// from before there were any.
    pub fn strip(&self, strip: Option<(&[u8], Strip)>) {
        if !self.takes_strip() || (strip.as_ref().is_some_and(|(_, s)| s.layout.is_some()) && !self.takes_blocks()) {
            return;
        }
        let picture = strip.as_ref().map_or(&[][..], |(picture, _)| picture);
        let strip = strip.as_ref().map(|(picture, strip)| Box::new(Strip { picture: picture.len() as u32, ..strip.clone() }));
        self.send(&FromPlugin::Strip { strip }, picture);
    }

    /// Whether this FinalTools has a place for a preview beside its results ([`Plugin::preview`]).
    pub fn takes_previews(&self) -> bool {
        #[cfg(windows)]
        return self.link().is_none_or(|l| l.takes_previews());
        #[cfg(not(windows))]
        true
    }

    /// Window `window` of the plug-in's, or of a program it started, shows something of the file with this number: its content, or
    /// why there is none. FinalTools puts it in its place, gives it its size and shows it. Once for each file, and again when
    /// it is another window.
    pub fn preview(&self, number: u32, window: u64) {
        if self.takes_previews() {
            self.send(&FromPlugin::Preview { number, window, trouble: String::new() }, &[]);
        }
    }

    /// There is no window that could show the file with this number, for this reason: a sentence for the person.
    pub fn no_preview(&self, number: u32, trouble: &str) {
        if self.takes_previews() {
            self.send(&FromPlugin::Preview { number, window: 0, trouble: trouble.to_string() }, &[]);
        }
    }

    /// Whether this FinalTools has a place in its panel for a window of the plug-in's own ([`ft_plugin_core::ui::Kind::Window`]).
    /// One from before it has not, and there the window is one like any other.
    pub fn is_hosted(&self) -> bool {
        #[cfg(windows)]
        return self.link().is_none_or(|l| l.is_hosted());
        #[cfg(not(windows))]
        true
    }

    /// The person pressed the plug-in's own window in the panel: FinalTools' input window comes to the front if another
    /// program is there. Nothing where it is not [`Remote::is_hosted`].
    pub fn front(&self) {
        if !self.is_hosted() {
            return;
        }
        #[cfg(windows)]
        if let Some(link) = self.link() {
            link.let_come_forward();
        }
        self.send(&FromPlugin::Front, &[]);
    }

    /// Calls `tool` of the service in the manifest's `app` with `arguments`, a JSON object. Only when `Open` carried `app`: a
    /// host from before it ends a plug-in that asks.
    pub fn tool(&self, request: RequestId, tool: &str, arguments: &[u8]) {
        self.send(&FromPlugin::Tool { request, tool: tool.to_string() }, arguments);
    }

    /// Shows the person where the service in the manifest's `app` is connected. Only when `Open` carried `app`, and while
    /// handling an event, once for each: the host passes over any other.
    pub fn connect(&self) {
        self.send(&FromPlugin::Connect, &[]);
    }

    /// Asks for a pass for what the manifest's `account` says. The answer's payload is the pass. Only when `Open` carried
    /// `account`. The first time FinalTools asks the person, if this is sent while handling an event.
    pub fn pass(&self, request: RequestId) {
        self.send(&FromPlugin::Pass { request }, &[]);
    }

    /// Opens the sign-in to the person's FinalTools account in their browser. Only when `Open` carried `account`, and while
    /// handling an event, once for each: the host passes over any other.
    pub fn sign_in(&self) {
        self.send(&FromPlugin::SignIn, &[]);
    }

    /// The answer to [`Plugin::removing`]: whether the plug-in is to be removed. The last thing of all, after what was to be
    /// deleted is and the person has seen what could not be: the host ends the process.
    pub fn removal(&self, go: bool) {
        self.send(&FromPlugin::Removal { go }, &[]);
    }

    /// Whether the plug-in, whose manifest has `may_stay`, is kept running when its last window is gone and started with FinalTools:
    /// the person's choice, off until they make it. None where that cannot be had: with another manifest, and in a FinalTools
    /// from before there was such a choice.
    pub fn stays(&self) -> Option<bool> {
        #[cfg(windows)]
        return self.link().map_or(Some(false), |l| l.stays());
        #[cfg(not(windows))]
        Some(false)
    }

    /// Asks for the plug-in to be kept running, or not to be any more: what the person set in a window of its own.
    /// [`Plugin::stays`] says what came of it, once for several asked in a row. Does nothing where [`Remote::stays`] is none.
    pub fn stay(&self, on: bool) {
        if self.stays().is_some() {
            self.send(&FromPlugin::Stay { on }, &[]);
        }
    }

    /// Tells the host of a window that comes up without an `Open`, as from the plug-in's icon in the taskbar, so that FinalTools does
    /// not end the plug-in for an update meanwhile. [`Remote::close`] when it is gone. Does nothing where [`Remote::stays`] is
    /// none.
    pub fn opened(&self) {
        if self.stays().is_some() {
            self.send(&FromPlugin::Opened, &[]);
        }
    }

    pub fn close(&self) {
        self.send(&FromPlugin::Close, &[]);
    }
}

/// The answer as the host takes it.
fn tidy(answer: Answer) -> Option<Answer> {
    let line = |text: &str, most: usize| {
        // A line break or a tab is a space between words, and any other control character nothing.
        let words = text.split_whitespace().map(|word| word.chars().filter(|c| !c.is_control()).collect::<String>());
        let line = words.filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ");
        if line.chars().nth(most).is_none() {
            return line;
        }
        line.chars().take(most - 1).chain(['…']).collect()
    };
    let answer = Answer {
        title: line(&answer.title, MAX_ANSWER_TITLE),
        note: line(&answer.note, MAX_ANSWER_TITLE),
        text: line(&answer.text, MAX_ANSWER),
        enter: line(&answer.enter, MAX_ANSWER_ENTER),
        offer: answer.offer,
    };
    (!answer.title.is_empty()).then_some(answer)
}

/// What the host told the plug-in.
#[cfg(windows)]
impl Remote {
    fn link(&self) -> Option<&process::Link> {
        match &self.way {
            Way::Process(link) => Some(link),
            Way::Test(_) => None,
        }
    }

    /// The plug-in's own folder, for a database or a cache. The host makes it, and removes it with the plug-in. Empty in
    /// a test.
    pub fn data_dir(&self) -> &std::path::Path {
        self.link().map_or(std::path::Path::new(""), process::Link::data_dir)
    }

    /// Whether the person's theme is the dark one.
    pub fn dark(&self) -> bool {
        self.link().is_some_and(process::Link::dark)
    }

    /// The language FinalTools shows itself in, as a tag: `zh-CN` or `en` now, and others may come. For one it has no texts in, a
    /// plug-in shows its English ones. Empty in a FinalTools from before it said, and in a test.
    pub fn language(&self) -> String {
        self.link().map(process::Link::language).unwrap_or_default()
    }

    /// The host has said that the process is to end: a long piece of work may stop here.
    pub fn quitting(&self) -> bool {
        self.link().is_some_and(process::Link::quitting)
    }
}

/// One message to the plug-in: the settings' by their own hooks, and any other as it is.
fn hand<P: Plugin>(plugin: &mut P, message: ToPlugin, payload: &[u8], host: &mut Host) {
    let trouble = match message {
        ToPlugin::SettingsOpen { session, record } => {
            host.remote.settings.store(u64::from(session) + 1, Ordering::Release);
            plugin.settings_open(record, payload, host);
            None
        }
        ToPlugin::Set { id, value, .. } => plugin.changed(&id, value, host).err().map(|text| Trouble { row: id, text }),
        ToPlugin::SettingsClose { .. } => {
            host.remote.settings.store(0, Ordering::Release);
            return plugin.settings_closed(host);
        }
        message => return plugin.handle(message, payload, host),
    };
    let mut page = plugin.settings(host);
    // The row may be gone with what was done.
    if let Some(trouble) = trouble.filter(|t| page.row(&t.row).is_some()) {
        page.trouble = Some(trouble);
    }
    host.settings(page);
}

thread_local! {
    /// The frames sent in the test that runs on this thread.
    static OUTBOX: Arc<Outbox> = Arc::default();
    static SETTINGS: Arc<AtomicU64> = Arc::default();
}

/// In a test: the frames sent since the last call, decoded, in order; those of a thread of the plug-in's too, as far as
/// it got. Panics on a frame the host would refuse.
pub fn sent() -> Vec<(FromPlugin, Vec<u8>)> {
    let frames = OUTBOX.with(|o| std::mem::take(&mut *o.lock().unwrap_or_else(PoisonError::into_inner)));
    let read = |frame: Vec<u8>| {
        let (message, payload) = wire::from_plugin(&frame).expect("a frame the host can read");
        (message, payload.to_vec())
    };
    frames.into_iter().map(read).collect()
}

/// In a test: one message to a plug-in, as the host would deliver it; the answers are in [`sent`].
pub fn deliver<P: Plugin>(plugin: &mut P, message: ToPlugin, payload: &[u8]) {
    hand(plugin, message, payload, &mut Host::default());
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_plugin_core::ui::{Kind, Node};

    #[derive(Default)]
    struct Counter {
        seen: u32,
    }

    impl Plugin for Counter {
        fn handle(&mut self, message: ToPlugin, payload: &[u8], host: &mut Host) {
            self.seen += 1;
            if let ToPlugin::Close = message {
                host.close();
            } else {
                host.ui(Tree { root: Node { id: format!("n{}-{}", self.seen, payload.len()), kind: Kind::Divider } });
            }
        }
    }

    #[test]
    fn blocks_frame_keeps_the_picture_order_and_lengths() {
        use ft_plugin_core::blocks::{Kind, Layout, Node};
        let root = Node::row(0, vec![Node::new(Kind::Image { index: 1 }), Node::new(Kind::Image { index: 0 })]);
        Host::default().blocks(Layout::new(95, root), &[&[3, 4], &[5]]);
        let out = sent();
        assert_eq!(out[0].1, [3, 4, 5]);
        assert!(out[0].0.check(3).is_ok());
        assert!(out[0].0.check(2).is_err());
        let FromPlugin::Strip { strip: Some(s) } = &out[0].0 else { panic!("missing layout") };
        assert_eq!(s.layout.as_ref().unwrap().images, [2, 1]);
    }

    #[test]
    fn what_moves_around_a_gauge_follows_its_icon() {
        let frames = Frames { count: 24, fps: 12 };
        let own = Moving { light: &[2, 3], dark: &[4], frames };
        Host::default().moving_gauges(&[(&[1], Gauge::default(), Some(own)), (&[5, 6], Gauge::default(), None)]);
        // What the plug-in left in it says nothing.
        Host::default().gauges(&[(&[7], Gauge { moving: Some(Around { light: 9, dark: 9, frames }), ..Gauge::default() })]);
        let out = sent();
        assert_eq!((&out[0].1[..], &out[1].1[..]), (&[1, 2, 3, 4, 5, 6][..], &[7][..]));
        assert!(out[0].0.check(6).is_ok() && out[1].0.check(1).is_ok());
        let FromPlugin::Gauges { gauges } = &out[0].0 else { panic!("gauges") };
        assert_eq!((gauges[0].moving, gauges[1].moving), (Some(Around { light: 2, dark: 1, frames }), None));
    }

    #[test]
    fn a_plug_in_with_nothing_to_say_says_so() {
        Counter::default().ask(3, "love", AskFrom::Typed, &mut Host::default());
        assert_eq!(sent(), [(FromPlugin::Answer { ask: 3, answer: None }, vec![])]);
    }

    #[test]
    fn an_answer_is_made_to_fit() {
        let said = |answer: Answer| {
            Host::default().answer(1, Some(answer));
            let (message, _) = sent().pop().unwrap();
            assert_eq!(message.check(0), Ok(()));
            let FromPlugin::Answer { ask: 1, answer } = message else { panic!("{message:?}") };
            answer
        };
        let whole = Answer { title: "词".repeat(MAX_ANSWER_TITLE), note: "/lʌv/".into(), text: "n. 爱".into(), enter: "打开".into(), offer: true };
        assert_eq!(said(whole.clone()), Some(whole.clone()), "what fits is as it was");
        let got = said(Answer { title: "a".repeat(MAX_ANSWER_TITLE + 1), note: " a\u{0}\u{1b}b ".into(), text: "n. 爱\r\n\tv.  爱".repeat(50), enter: "x".repeat(99), offer: false }).unwrap();
        assert_eq!(got.title, "a".repeat(MAX_ANSWER_TITLE - 1) + "…");
        assert_eq!(got.note, "ab");
        assert!(got.text.starts_with("n. 爱 v. 爱") && got.text.ends_with('…') && got.text.chars().count() == MAX_ANSWER, "{}", got.text);
        assert_eq!(got.enter.chars().count(), MAX_ANSWER_ENTER);
        for none in ["", " \n", "\u{0}"] {
            assert_eq!(said(Answer { title: none.into(), ..whole.clone() }), None, "{none:?}");
        }
    }

    #[test]
    fn a_paste_is_whole_or_none() {
        let host = Host::default();
        for (text, went) in [("爱\n".to_string(), true), ("a".repeat(MAX_PASTE), true), (String::new(), false), ("a".repeat(MAX_PASTE + 1), false), ("a\0b".into(), false)] {
            host.paste(&text);
            let expected: Vec<_> = went.then(|| (FromPlugin::Paste, text.into_bytes())).into_iter().collect();
            assert_eq!(sent(), expected);
        }
    }

    #[test]
    fn what_a_test_delivers_is_answered_into_sent() {
        let mut plugin = Counter::default();
        deliver(&mut plugin, ToPlugin::Input { text: "hi".into() }, &[]);
        deliver(&mut plugin, ToPlugin::Close, &[]);
        let out = sent();
        assert_eq!(out.len(), 2);
        assert_eq!(out[1].0, FromPlugin::Close);
    }

    #[test]
    fn what_a_thread_of_the_plug_in_sends_is_in_the_test_that_made_it() {
        let remote = Host::default().remote();
        let elsewhere = std::thread::spawn(move || {
            remote.notify("done", Level::Info);
            sent().len()
        });
        assert_eq!(elsewhere.join().unwrap(), 0, "that thread is no test of its own");
        assert_eq!(sent(), [(FromPlugin::Notify { text: "done".into(), level: Level::Info }, vec![])]);
        assert!(sent().is_empty());
    }
}
