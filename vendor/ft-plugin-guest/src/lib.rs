//! What a plug-in is written with (`docs/08-plugins/native.md`, section 3). It is a Windows program whose `main` is [`run`]
//! with a type that implements [`Plugin`]: this crate reads what FinalTools says, hands it over one message at a time, and
//! gives the way back, [`Host`], or [`Remote`] for a thread. Beside that the program is the author's own: its threads, its
//! windows, its files.
//!
//! In a test there is no FinalTools. [`deliver`] hands a message over and [`sent`] gives what came back.

use std::ops::Deref;
use std::sync::{Arc, Mutex, PoisonError};

use ft_plugin_core::protocol::{FileId, FromPlugin, Gauge, Level, RequestId, ToPlugin};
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

    /// The input window came up with this plug-in's gauges ([`Remote::gauges`]) or its strip ([`Remote::strip`]). What they show may be old by now:
    /// a thread sees to that, and sends them again.
    fn shown(&mut self, _host: &mut Host) {}

    /// The person did this on the plug-in's strip ([`Remote::strip`]). What it changes is sent with the next strip.
    fn strip(&mut self, _act: Act, _host: &mut Host) {}

    /// The process ends when this returns, and soon in any case.
    fn quit(&mut self, _host: &mut Host) {}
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

/// The way back to the host: every method that sends, sends one frame.
#[derive(Clone, Debug, Default)]
pub struct Remote {
    way: Way,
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
        #[cfg(windows)]
        if self.link().is_some_and(|l| !l.takes_gauges()) {
            return;
        }
        let icons = gauges.iter().flat_map(|(icon, ..)| icon.iter().copied()).collect::<Vec<u8>>();
        let gauges = gauges.iter().map(|(icon, gauge)| Gauge { icon: icon.len() as u32, ..gauge.clone() }).collect();
        self.send(&FromPlugin::Gauges { gauges }, &icons);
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

    pub fn close(&self) {
        self.send(&FromPlugin::Close, &[]);
    }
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

    /// The host has said that the process is to end: a long piece of work may stop here.
    pub fn quitting(&self) -> bool {
        self.link().is_some_and(process::Link::quitting)
    }
}

thread_local! {
    /// The frames sent in the test that runs on this thread.
    static OUTBOX: Arc<Outbox> = Arc::default();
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
    plugin.handle(message, payload, &mut Host::default());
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
