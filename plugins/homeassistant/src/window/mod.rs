//! The window that stands in FinalTools' panel, and all the plug-in is for the person: the whole house to look at and to use.
//! FinalTools keeps the keyboard, so what is typed and pressed comes by way of it.

mod board;
#[cfg(test)]
mod look;
mod over;
mod parts;
mod sign_in;
#[cfg(test)]
mod tests;
pub mod theme;
mod view;

use std::future::poll_fn;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Poll, Waker};

use ft_plugin_guest::Remote;
use own_window::hosted::Stand;

pub use board::Board;

use crate::kept::{Account, Folder};
use crate::link::{Link, Patience};
use crate::sign_in::Ways;

/// From other threads to the one with the window.
#[derive(Clone, Default)]
pub struct Bell(Arc<Mutex<(bool, Option<Waker>)>>);

impl Bell {
    pub fn ring(&self) {
        let mut own = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        own.0 = true;
        if let Some(waker) = own.1.take() {
            waker.wake();
        }
    }

    async fn rung(&self) {
        poll_fn(|cx| {
            let mut own = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            if std::mem::take(&mut own.0) {
                return Poll::Ready(());
            }
            own.1 = Some(cx.waker().clone());
            Poll::Pending
        })
        .await
    }
}

/// A connection, and what rings when there is something new in it.
pub struct Line {
    account: Account,
    link: Arc<Link>,
    bell: Bell,
}

impl Line {
    pub fn new(account: Account, patience: Patience, bell: Bell) -> Line {
        let rings = bell.clone();
        let link = Link::new(account.clone(), patience, move || rings.ring());
        Line {
            account,
            link: Arc::new(link),
            bell,
        }
    }
}

/// What the window needs of the computer.
#[derive(Clone)]
pub struct Tools {
    pub ways: Ways,
    /// True inside once Enter is not held down.
    pub let_go: Arc<dyn Fn() -> Arc<AtomicBool> + Send + Sync>,
    pub patience: Patience,
}

/// What a window begins with.
pub struct Begin {
    pub folder: Folder,
    pub remote: Remote,
    pub tools: Tools,
    /// None for who has not signed in.
    pub line: Option<Line>,
}

/// Where the window is. Neither is there for one without a FinalTools, which has a ground of its own.
#[derive(Default)]
pub struct Place {
    pub window: Option<u64>,
    pub stand: Option<Stand>,
}
