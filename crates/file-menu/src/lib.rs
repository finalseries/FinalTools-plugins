//! Entries in File Explorer's right-click menu ("Show more options" on Windows 11) for as long as a program runs.
//!
//! Nothing of it is loaded into Explorer. What the menu shows is in the person's own part of the registry, and Explorer hands
//! what was chosen, with all of the files at once, to an object of the running program (`DelegateExecute`,
//! <https://learn.microsoft.com/en-us/windows/win32/shell/context-menu-handlers>). No program is named there that could be
//! started: without this one an entry does nothing.
//!
//! The entries go when [`Menu`] does. They are written as volatile, so that those of a program that was killed are gone when
//! the person signs out, and the next start puts them right.

#![cfg(windows)]
#![deny(unsafe_code)]

#[allow(unsafe_code)]
mod keys;
#[allow(unsafe_code)]
mod serve;

use std::path::PathBuf;

/// Explorer shows no more below one entry, in all of its lists together, and says nothing of the rest. Those with a list count,
/// and those that are not shown for a file do not.
pub const MOST: usize = 16;
/// With more files than these Explorer leaves out every entry that has a list, whoever it is of. Only a DLL in Explorer could
/// change that.
pub const MOST_FILES: usize = 100;

/// Whose entries they are. No two programs have the same.
#[derive(Clone, Debug)]
pub struct Owner {
    /// Letters, digits and dots: a name in the registry.
    pub key: &'static str,
    /// Of the object Explorer hands the files to.
    pub class: u128,
    /// What the entry is called that has all others.
    pub title: String,
    /// A file with a picture, and which of it.
    pub icon: Option<String>,
}

/// What is shown for files whose names end like this.
#[derive(Clone, Debug)]
pub struct Group {
    /// Letters and digits, for each group others.
    pub name: &'static str,
    /// For one that has an entry of its own beside that of the owner's title: what that is called.
    pub title: Option<String>,
    /// Without the dot, in lower case.
    pub extensions: Vec<&'static str>,
    pub items: Vec<Item>,
}

impl Group {
    /// How many there are at most for a file with this at the end of its name.
    pub fn count(&self, extension: &str) -> usize {
        fn count(items: &[Item], extension: &str) -> usize {
            let shown = items.iter().filter(|i| !i.when.not.contains(&extension));
            let each = shown.map(|i| match &i.what {
                What::Do(_) => 1,
                What::More(items) => 1 + count(items, extension),
            });
            each.sum()
        }
        count(&self.items, extension)
    }
}

#[derive(Clone, Debug)]
pub struct Item {
    pub label: String,
    pub what: What,
    pub when: When,
    /// A line above it.
    pub line: bool,
}

#[derive(Clone, Debug)]
pub enum What {
    /// The program is told this number.
    Do(u16),
    More(Vec<Item>),
}

/// When it is shown. How many files there are cannot be said here: Explorer has nothing for it.
#[derive(Clone, Debug, Default)]
pub struct When {
    /// Not for a file with one of these at the end of its name.
    pub not: Vec<&'static str>,
    /// Only for one with more bytes than these.
    pub over: Option<u64>,
}

impl Item {
    pub fn new(label: impl Into<String>, number: u16) -> Item {
        Item {
            label: label.into(),
            what: What::Do(number),
            when: When::default(),
            line: false,
        }
    }

    pub fn more(label: impl Into<String>, items: Vec<Item>) -> Item {
        Item {
            what: What::More(items),
            ..Item::new(label, 0)
        }
    }

    pub fn not(mut self, extensions: &[&'static str]) -> Item {
        self.when.not = extensions.to_vec();
        self
    }

    pub fn over(mut self, bytes: u64) -> Item {
        self.when.over = Some(bytes);
        self
    }

    pub fn line(mut self) -> Item {
        self.line = true;
        self
    }
}

/// As long as there is this, there are the entries.
pub struct Menu {
    _link: serve::Link,
}

impl Menu {
    /// Not with more than [`MOST`] below one entry. `chosen` is told of the files and the number, on a thread of its own that Explorer waits for: it is to hand them on.
    pub fn start(
        owner: Owner,
        groups: Vec<Group>,
        chosen: impl Fn(Vec<PathBuf>, u16) + Send + 'static,
    ) -> std::io::Result<Menu> {
        let is_full = |g: &Group| g.extensions.iter().any(|e| g.count(e) > MOST);
        if let Some(group) = groups.iter().find(|g| is_full(g)) {
            let why = format!("more than {MOST} entries: {}", group.name);
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, why));
        }
        serve::start(owner, groups, Box::new(chosen)).map(|_link| Menu { _link })
    }
}
