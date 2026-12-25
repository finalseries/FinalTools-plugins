//! What the panel's components cannot do, and what is asked while there is no panel.

use std::path::{Path, PathBuf};

/// What another device wants to send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    /// Who, in the words it calls itself.
    pub who: String,
    pub ip: String,
    /// The names, all of them fit to be shown.
    pub files: Vec<String>,
    pub size: u64,
    /// Whether it has shown who it is, so that it can be known again.
    pub known: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    No,
    Yes,
    /// And without a question from now on.
    Always,
}

pub trait Desktop: Send + Sync {
    /// The files the person chooses; none when they think better of it.
    fn files(&self) -> Vec<PathBuf>;
    /// A folder, for what the title says.
    fn folder(&self, title: &str) -> Option<PathBuf>;
    /// Asks, over whatever is on the screen, until there is an answer or `gone` says that nobody waits for one.
    fn ask(&self, question: &Question, gone: &mut dyn FnMut() -> bool) -> Answer;
    /// Shows a message until the person has read it; true when they want it on the clipboard.
    fn message(&self, who: &str, text: &str) -> bool;
    /// Says that something came, while there is no panel to show it, until `gone`; true when they want to see it.
    fn arrived(&self, who: &str, what: &str, gone: &mut dyn FnMut() -> bool) -> bool;
    fn copy(&self, text: &str) -> bool;
    /// Opens the folder this is in, with it selected.
    fn reveal(&self, path: &Path);
}
