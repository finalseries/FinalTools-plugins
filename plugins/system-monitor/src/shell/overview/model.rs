//! What the pages and the shared text are both made of, so that neither says anything the other does not.
use gpui::SharedString;

use super::super::icons;
use crate::source::Shown;
use crate::words::{self, Word};

/// What is read once, as it is told.
pub type Rows = Vec<(SharedString, SharedString)>;

/// How much of something is used.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub share: f32,
    /// There is little left.
    pub is_low: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub label: SharedString,
    pub text: SharedString,
    /// Why there is no value.
    pub why: Option<SharedString>,
    pub bar: Option<Bar>,
}

impl Row {
    pub fn new(label: impl Into<SharedString>, text: impl Into<SharedString>) -> Row {
        Row {
            label: label.into(),
            text: text.into(),
            why: None,
            bar: None,
        }
    }

    pub fn of(label: Word, text: impl Into<SharedString>) -> Row {
        Row::new(label.text(), text)
    }

    pub fn shown(label: Word, of: Shown<SharedString>) -> Row {
        match of {
            Shown::Value(text) => Row::of(label, text),
            Shown::Reading => Row::of(label, words::READING.text()),
            Shown::Unavailable(lack) => Row {
                why: Some(crate::processes::field::why(lack).text()),
                ..Row::of(label, words::UNAVAILABLE.text())
            },
        }
    }

    pub fn with_bar(mut self, share: f64, is_low: bool) -> Row {
        let share = share.clamp(0., 1.) as f32;
        self.bar = Some(Bar { share, is_low });
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    Rows(Vec<Row>),
    /// Short names without anything to say of each.
    Names(Vec<SharedString>),
    Table(Vec<SharedString>, Vec<Vec<SharedString>>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub title: SharedString,
    pub body: Body,
}

impl Group {
    pub fn is_empty(&self) -> bool {
        match &self.body {
            Body::Rows(all) => all.is_empty(),
            Body::Names(all) => all.is_empty(),
            Body::Table(_, all) => all.is_empty(),
        }
    }
}

/// One of the few numbers that are large.
#[derive(Clone, Debug, PartialEq)]
pub struct Figure {
    pub label: SharedString,
    pub number: SharedString,
    pub unit: SharedString,
}

impl Figure {
    pub fn new(
        label: Word,
        number: impl Into<SharedString>,
        unit: impl Into<SharedString>,
    ) -> Figure {
        Figure {
            label: label.text(),
            number: number.into(),
            unit: unit.into(),
        }
    }

    /// Of a value with its unit behind it.
    pub fn apart(label: Word, text: &str) -> Figure {
        let (number, unit) = crate::performance::units::apart(text);
        Figure::new(label, number, unit)
    }
}

/// What is drawn because it says something. All of it is in the groups, too.
#[derive(Clone, Debug, PartialEq)]
pub enum Drawn {
    Cores {
        fast: u32,
        saving: u32,
        cache: Option<SharedString>,
    },
    /// What is in each slot, and its name.
    Slots(Vec<(Option<SharedString>, SharedString)>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sheet {
    pub title: SharedString,
    pub subtitle: SharedString,
    pub figures: Vec<Figure>,
    pub drawn: Option<Drawn>,
    pub note: Option<SharedString>,
    pub groups: Vec<Group>,
}

impl Sheet {
    pub fn rows(&mut self, title: impl Into<SharedString>, rows: Vec<Row>) {
        self.add(title.into(), Body::Rows(rows));
    }

    pub fn told(&mut self, title: Word, rows: &Rows) {
        let rows = rows
            .iter()
            .map(|(label, text)| Row::new(label.clone(), text.clone()));
        self.rows(title.text(), rows.collect());
    }

    pub fn names(&mut self, title: Word, names: &[SharedString]) {
        self.add(title.text(), Body::Names(names.to_vec()));
    }

    pub fn table(&mut self, title: SharedString, heads: &[Word], rows: Vec<Vec<SharedString>>) {
        let heads = heads.iter().map(|w| w.text()).collect();
        self.add(title, Body::Table(heads, rows));
    }

    fn add(&mut self, title: SharedString, body: Body) {
        let group = Group { title, body };
        if !group.is_empty() {
            self.groups.push(group);
        }
    }
}

/// The parts of what is known of this computer. What is the person's own is none of them: it has its page and nothing else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Processor,
    Memory,
    Card,
    Display,
    Storage,
    System,
    Board,
    Network,
    Devices,
    Software,
    Programs,
    Drivers,
    Codecs,
    Sensors,
    /// Programs, services and what is started by itself. It has pages of its own and is only shared from here.
    Running,
}

impl Section {
    pub const ALL: [Section; 15] = [
        Section::Processor,
        Section::Memory,
        Section::Card,
        Section::Display,
        Section::Storage,
        Section::System,
        Section::Board,
        Section::Network,
        Section::Devices,
        Section::Software,
        Section::Programs,
        Section::Drivers,
        Section::Codecs,
        Section::Sensors,
        Section::Running,
    ];

    pub fn name(self) -> Word {
        match self {
            Section::Processor => words::PROCESSOR,
            Section::Memory => words::MEMORY,
            Section::Card => words::CARD,
            Section::Display => words::OVERVIEW_DISPLAY,
            Section::Storage => words::SYS_STORAGE,
            Section::System => words::SYS_SYSTEM,
            Section::Board => words::OVERVIEW_BOARD,
            Section::Network => words::NETWORK,
            Section::Devices => words::SYS_PERIPHERALS,
            Section::Software => words::SYS_SOFTWARE,
            Section::Programs => words::SYS_PROGRAMS,
            Section::Drivers => words::SYS_DRIVERS,
            Section::Codecs => words::SYS_GRAPHICS,
            Section::Sensors => words::SYS_HEALTH,
            Section::Running => words::SYS_NOW_RUNNING,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Section::Processor => "processor",
            Section::Memory => "memory",
            Section::Card => "card",
            Section::Display => "display",
            Section::Storage => "storage",
            Section::System => "system",
            Section::Board => "board",
            Section::Network => "network",
            Section::Devices => "devices",
            Section::Software => "software",
            Section::Programs => "programs",
            Section::Drivers => "drivers",
            Section::Codecs => "codecs",
            Section::Sensors => "sensors",
            Section::Running => "running",
        }
    }

    pub fn picture(self) -> (&'static str, (u32, u32)) {
        match self {
            Section::Processor => (icons::chip, (0x4aa8ff, 0x0a6cff)),
            Section::Memory => (icons::memory, (0x5fe07f, 0x17a647)),
            Section::Card => (icons::card, (0xc08bff, 0x7a3dff)),
            Section::Display => (icons::display, (0x8f93ff, 0x4a4fd8)),
            Section::Storage => (icons::drive, (0xffb84d, 0xf27a00)),
            Section::System => (icons::system, (0x6cb4ff, 0x2f6fe0)),
            Section::Board => (icons::board, (0x4cc9a0, 0x0f8a66)),
            Section::Network => (icons::links, (0x5ad8e6, 0x0093b8)),
            Section::Devices => (icons::mouse, (0xff8aa8, 0xe0395f)),
            Section::Software => (icons::command, (0x8a8f9c, 0x4a4f5b)),
            Section::Programs => (icons::program, (0x6cb4ff, 0x2f6fe0)),
            Section::Drivers => (icons::settings, (0xa9adb8, 0x6b707d)),
            Section::Codecs => (icons::film, (0xff9a76, 0xe8502a)),
            Section::Sensors => (icons::heat, (0xff8a7a, 0xe0352b)),
            Section::Running => (icons::processes, (0x4aa8ff, 0x0a6cff)),
        }
    }
}
