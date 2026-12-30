//! In which process something is that Windows only gives a number for: a service, or a connection. A number alone says
//! nothing (SM-REQ-301), so the process is named only when it is certain enough, and otherwise nothing is made up.

use std::sync::Arc;

use gpui::SharedString;

use crate::metrics::identity::Identity;
use crate::metrics::outside::Outside;
use crate::processes::field::{Cell, Part, State};
use crate::words::{self, Word};

/// Why it cannot be told which process has that number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doubt {
    /// The service is changing, or was while it was read: Windows does not vouch for the number then.
    Changing,
    /// No process has it.
    Gone,
    /// The one that has it began after the connection.
    Later,
    /// It is not the one that was there before.
    Another,
    /// It is not known when one of them began, or the processes could not be read.
    Unread,
}

#[derive(Clone, Debug)]
pub enum Host {
    /// The service is stopped.
    NotRunning,
    /// Windows gives no process for it.
    None,
    Of(Identity, Arc<Outside>),
    Unsure(u32, Doubt),
}

impl Host {
    pub fn pid(&self) -> Option<u32> {
        match self {
            Host::Of(id, _) => Some(id.pid),
            Host::Unsure(pid, _) => Some(*pid),
            _ => None,
        }
    }

    pub fn name(&self) -> Option<&Arc<Outside>> {
        match self {
            Host::Of(_, name) => Some(name),
            _ => None,
        }
    }

    pub fn id(&self) -> Option<&Identity> {
        match self {
            Host::Of(id, _) => Some(id),
            _ => None,
        }
    }

    fn lacking(&self) -> State {
        match self {
            Host::NotRunning => State::NotRunning,
            Host::None => State::NoProcess,
            _ => State::Unsure,
        }
    }

    pub fn pid_cell(&self) -> Cell {
        vec![match self.pid() {
            Some(pid) => Part::Own(pid.to_string().into()),
            None => Part::State(self.lacking()),
        }]
    }

    pub fn name_cell(&self) -> Cell {
        vec![match self.name() {
            Some(name) => Part::Outside(name.as_ref().clone()),
            None => Part::State(self.lacking()),
        }]
    }

    /// Why it cannot be told which process that is, although Windows gave a number.
    pub fn doubt(&self) -> Option<SharedString> {
        match self {
            Host::Unsure(_, doubt) => Some(doubt.why().text()),
            _ => None,
        }
    }

    /// Why nobody can go to its process.
    pub fn why_not(&self) -> Option<SharedString> {
        match self {
            Host::Of(..) => None,
            Host::Unsure(_, doubt) => Some(doubt.why().text()),
            _ => Some(self.lacking().whole()),
        }
    }
}

impl Doubt {
    pub fn why(self) -> Word {
        match self {
            Doubt::Changing => words::DOUBT_CHANGING,
            Doubt::Gone => words::DOUBT_GONE,
            Doubt::Later => words::DOUBT_LATER,
            Doubt::Another => words::DOUBT_ANOTHER,
            Doubt::Unread => words::DOUBT_UNREAD,
        }
    }
}
