//! The panel's part in the canvas: it opens it, and tells it by [`crate::shared`] what it needs to know.

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

use ft_plugin_guest::core::protocol::Level;
use ft_plugin_guest::Host;
use own_window::beside;

use crate::chatgpt::Session;
use crate::shared::{Handed, Lock, Shared};
use crate::{canvas, ImageGen};

/// How long the panel stands still for the canvas, which writes in no time.
const SOON: Duration = Duration::from_millis(300);
/// And while that renews the sign-in.
const RENEWAL: Duration = Duration::from_secs(4);

#[derive(Default)]
pub struct Side {
    /// None before the panel is open.
    shared: Option<Shared>,
    /// Held while the sign-in is renewed here.
    lock: Option<Lock>,
    /// What there is, as far as the panel knows.
    last: Option<Handed>,
    /// Keeps the panel from being closed by the canvas that comes up.
    stay: Option<Arc<AtomicBool>>,
}

/// What the canvas has when the sign-in is to be renewed.
pub enum Found {
    /// It was renewed there, or found to be no good any more.
    Newer(Option<Session>),
    /// It is being renewed there, for longer than one waits.
    Busy,
    /// The canvas waits from now on, until [`Side::renewed`] or [`Side::unlock`].
    Same,
}

impl Side {
    pub fn new(folder: &Path) -> Side {
        Side {
            shared: Shared::new(folder),
            ..Side::default()
        }
    }

    /// The panel is opened or closed by somebody else, so a canvas that is coming up is not to close it.
    pub fn stay(&mut self) {
        if let Some(stay) = self.stay.take() {
            beside::cancel_leave(&stay);
        }
    }

    /// There is a canvas, or was one, that reads what is written.
    fn used(&self) -> Option<&Shared> {
        self.shared.as_ref().filter(|s| s.changed().is_some())
    }

    pub fn before_renewal(&mut self, session: &Session) -> Found {
        let Some(shared) = self.used() else {
            return Found::Same;
        };
        let Some(lock) = shared.lock(RENEWAL) else {
            return Found::Busy;
        };
        if let Some(now) = shared.load() {
            if now.follows(session) && now.session.as_ref() != Some(session) {
                return Found::Newer(now.session);
            }
        }
        self.lock = Some(lock);
        Found::Same
    }

    /// The answer came: `session` is the one there is now, if the one before was not refused.
    pub fn renewed(&mut self, session: &Option<Session>, status: u16) {
        let (Some(lock), Some(shared)) = (self.lock.take(), &self.shared) else {
            return;
        };
        if !matches!(status, 200 | 400 | 401) {
            return;
        }
        if let Some(mut now) = shared.load() {
            now.sign(session.clone(), true);
            if shared.write(&lock, &now).is_some() {
                self.last = Some(now);
            }
        }
    }

    pub fn unlock(&mut self) {
        self.lock = None;
    }
}

impl ImageGen {
    /// The canvas has what the panel has, and the panel a sign-in that was renewed there. `first`: there was no canvas yet.
    pub(crate) fn share(&mut self, first: bool, host: &Host) -> bool {
        // What is not kept in the record is in no other file either. The one who renews writes when it is over.
        if !self.keeps || self.side.lock.is_some() {
            return false;
        }
        let Some(shared) = self.side.shared.clone() else {
            return false;
        };
        if !first && shared.changed().is_none() {
            return false;
        }
        let params = self.settings.params(self.lane);
        let mut new = Handed {
            dark: host.dark(),
            lane: self.lane,
            model: params.model,
            quality: params.quality,
            shape: self.settings.shape.clone(),
            key: self.openai.key.clone(),
            gemini_key: self.gemini.key.clone(),
            ..Handed::default()
        };
        let same = |last: &Handed, new: &mut Handed| {
            (new.v, new.session, new.from) = (last.v, last.session.clone(), last.from.clone());
            *last == *new
        };
        if let Some(last) = &self.side.last {
            if last.session == self.session && same(last, &mut new) {
                return true;
            }
        }
        let Some(lock) = shared.lock(SOON) else {
            return false;
        };
        let now = shared.load().unwrap_or_default();
        let stale = |s: &Session| now.follows(s) && now.session.as_ref() != Some(s);
        if self.session.as_ref().is_some_and(stale) {
            self.session.clone_from(&now.session);
            self.changed = true;
        }
        let same = same(&now, &mut new);
        if now.session != self.session {
            new.sign(self.session.clone(), false);
        } else if same && !first {
            self.side.last = Some(now);
            return true;
        }
        let wrote = shared.write(&lock, &new).is_some();
        if wrote {
            self.side.last = shared.load();
        }
        wrote
    }

    pub(crate) fn hand_over(&mut self, host: &mut Host) {
        if self.host_ok {
            self.share(false, host);
        }
    }

    /// Something would be lost with the panel.
    fn holds(&self) -> bool {
        let loose = self
            .entries
            .iter()
            .any(|e| e.unsaved() || e.writing.is_some());
        let written = !self.prompt.is_empty() || !self.references.is_empty();
        self.active() > 0 || self.sign_in.request().is_some() || loose || written
    }

    /// Brings the canvas up. The panel goes then, unless there is something in it that would be lost.
    pub(crate) fn open_canvas(&mut self, host: &mut Host) {
        if !self.keeps {
            let why = "这次没有读到记录，不能把登录和密钥交给画布；重新打开面板再试";
            return host.notify(why, Level::Warning);
        }
        if !self.share(true, host) {
            let why = "画布没有打开，再试一次";
            return host.notify(why, Level::Error);
        }
        self.side.stay();
        let stay = Arc::new(AtomicBool::new(self.holds()));
        let place = canvas::app::place(host.data_dir());
        if beside::leave(&place, host.remote(), stay.clone()) {
            self.side.stay = Some(stay);
        } else {
            host.notify("画布没有打开，再试一次", Level::Error);
        }
    }
}
