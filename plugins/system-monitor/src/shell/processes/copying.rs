//! What goes from the page into the clipboard. All but the command line is without what is the person's own (SM-REQ-431 to
//! 438).

use std::cell::OnceCell;
use std::sync::mpsc::{channel, Sender};

use gpui::{Context, SharedString, Window};

use super::super::listed::on_pane;
use super::super::saying::Saying;
use super::super::{Letter, Page, Question, Shell};
use super::ends::name;
use crate::metrics::identity::Identity;
use crate::metrics::outside::Outside;
use crate::processes::copy::{self, Copied as Done};
use crate::processes::field::{cell, cell_of_group, Cell, Field};
use crate::processes::names;
use crate::processes::table::Of;
use crate::words::{self, Word};

/// What was done to it, for the word on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copied {
    replaced: usize,
    left_out: Vec<Field>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotCopied {
    Busy,
    /// It is not known what is the person's own.
    NoNames,
}

/// A command line that is asked about: the very one that was shown (SM-EDGE-411).
#[derive(Clone, Debug, PartialEq)]
pub struct CommandLine {
    of: (Outside, Identity),
    text: Outside,
    marks: usize,
}

/// Does what is to be copied one after the other, in the order in which it was asked for: what is copied last stays.
#[derive(Default)]
pub struct Copying(OnceCell<Sender<Job>>);

type Job = Box<dyn FnOnce() + Send>;

impl Copying {
    fn add(&self, job: impl FnOnce() + Send + 'static) {
        let jobs = self.0.get_or_init(|| {
            let (jobs, next) = channel::<Job>();
            std::thread::spawn(move || next.into_iter().for_each(|job| job()));
            jobs
        });
        let _ = jobs.send(Box::new(job));
    }
}

impl CommandLine {
    pub fn name(&self) -> String {
        name(&self.of.0, &self.of.1)
    }

    fn has_zero(&self) -> bool {
        self.text.kept().contains(&0)
    }

    /// What is asked, and the buttons for the text as it came and for the one with marks.
    pub fn words(&self) -> (SharedString, Option<Word>, Option<Word>) {
        let mut what = Vec::new();
        if self.text.is_cut() {
            what.push(words::COPY_COMMAND_CUT.text());
        }
        if self.marks == 0 {
            return (what.join(lang::gap()).into(), Some(words::COPY_KEPT), None);
        }
        what.push(words::COPY_COMMAND_MARKS.with(&[&self.marks.to_string()]));
        let original = match self.has_zero() {
            true => {
                what.push(words::COPY_COMMAND_ZERO.text());
                None
            }
            false => Some(words::COPY_ORIGINAL),
        };
        (
            what.join(lang::gap()).into(),
            original,
            Some(words::COPY_MARKED),
        )
    }

    pub fn units(&self, with_marks: bool) -> Vec<u16> {
        match with_marks {
            true => self.text.shown().encode_utf16().collect(),
            false => self.text.kept().to_vec(),
        }
    }
}

impl Shell {
    pub(super) fn cell_of(&self, of: &Of, field: Field, has_ended: bool) -> Cell {
        let snapshot = self.processes.table.snapshot();
        let cards = snapshot.map_or(0, |s| s.cards.len());
        match of {
            Of::Process(of) => cell(of, field, cards, has_ended),
            Of::Group(of) => cell_of_group(of, field, cards, has_ended),
        }
    }

    /// The usual key for it: of a field that is looked at that one, and or else the row that is chosen (SM-REQ-438).
    pub(in super::super) fn copy_usual(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.asking.is_some() || (self.has_popup() && !self.is_sharing()) {
            return;
        }
        match self.page {
            Page::Processes => {}
            Page::Performance => return self.copy_item(),
            Page::Overview => return self.copy_overview(cx),
            Page::History => return self.copy_history(),
            page => return on_pane!(page, P => self.copy_in::<P>(window, cx), _ => {}),
        }
        let at = self.controls.get_mut().focused(window);
        match at.as_deref() {
            Some(super::closer::FIELDS) => self.copy_field(cx),
            Some(super::hosting::SERVICES) => self.copy_service(cx),
            _ => self.copy_row(cx),
        }
    }

    pub(super) fn copy_field(&mut self, cx: &mut Context<Self>) {
        if let Some((field, cell)) = self.closer_cell() {
            self.copy_cell(field, cell, cx);
        }
    }

    pub(super) fn copy_row(&mut self, cx: &mut Context<Self>) {
        let Some(of) = self.processes.table.chosen_one() else {
            return self.say(words::NOTHING_CHOSEN, cx);
        };
        let columns = self.columns();
        let cells: Vec<_> = columns
            .into_iter()
            .map(|field| (field, self.cell_of(&of, field, false)))
            .collect();
        self.copy(move |names| copy::row(cells, names));
    }

    pub(super) fn copy_cell(&mut self, field: Field, cell: Cell, cx: &mut Context<Self>) {
        if field == Field::Command {
            return self.say(words::NOT_COPIED_COMMAND, cx);
        }
        if field.is_private() {
            let word = words::NOT_COPIED_PRIVATE.with(&[&field.name().text()]);
            return self.say(word, cx);
        }
        self.copy(move |names| copy::cell(&cell, names));
    }

    /// Windows is asked for the names each time, which may take a moment: they may be others by now.
    pub(in super::super) fn copy(&self, made: impl FnOnce(&copy::Names) -> Done + Send + 'static) {
        let (mail, clipboard) = (self.mail.clone(), self.processes.clipboard.clone());
        let page = self.page;
        self.processes.copying.add(move || {
            let names = names::read();
            #[cfg(feature = "trial")]
            let names = names.map(crate::trial::names);
            let copied = match names {
                None => Err(NotCopied::NoNames),
                Some(names) => {
                    let done = made(&names);
                    let text: Vec<u16> = done.text.encode_utf16().collect();
                    let copied = clipboard(&text, false).then_some(Copied {
                        replaced: done.replaced,
                        left_out: done.left_out,
                    });
                    copied.ok_or(NotCopied::Busy)
                }
            };
            mail.send(Letter::Copied(page, copied));
        });
    }

    pub(in super::super) fn copied(
        &mut self,
        page: Page,
        result: Result<Copied, NotCopied>,
        cx: &mut Context<Self>,
    ) {
        let word = Saying::of(move || match &result {
            Ok(done) => {
                let mut word = words::COPIED.text().to_string();
                if done.replaced > 0 {
                    word += &words::COPIED_REPLACED.with(&[&done.replaced.to_string()]);
                }
                if !done.left_out.is_empty() {
                    let names = done.left_out.iter().map(|f| f.name().text().to_string());
                    let names: Vec<_> = names.collect();
                    word += &words::COPIED_WITHOUT.with(&[&names.join(&words::LIST.text())]);
                }
                word.into()
            }
            Err(NotCopied::Busy) => words::NOT_COPIED.text(),
            Err(NotCopied::NoNames) => words::NOT_COPIED_NAMES.text(),
        });
        self.say_on(page, word, cx);
    }

    /// At once if it is all there and can be seen as it is, and or else after a question (SM-REQ-432, 434).
    pub(super) fn ask_or_copy_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(closer) = &self.processes.closer else {
            return;
        };
        let text = closer.of.text(|d| &d.command).value();
        let Some(text) = text.filter(|t| !t.is_empty()).cloned() else {
            return;
        };
        let marks = text.letters().iter().filter(|(_, m)| m.is_some()).count();
        if marks == 0 && !text.is_cut() {
            return self.copy_command_line(text.kept().to_vec());
        }
        let of = CommandLine {
            of: ((*closer.of.of.name).clone(), *closer.of.id()),
            text,
            marks,
        };
        self.ask(Question::CopyCommand(of), window, cx);
    }

    pub(in super::super) fn copy_command_line(&self, text: Vec<u16>) {
        self.copy_private(text, Letter::CommandCopied);
    }

    /// As it is, and kept from the history and from other devices (SM-REQ-433, 839).
    pub(in super::super) fn copy_private(&self, text: Vec<u16>, done: fn(bool) -> Letter) {
        let (mail, clipboard) = (self.mail.clone(), self.processes.clipboard.clone());
        self.processes.copying.add(move || {
            mail.send(done(clipboard(&text, true)));
        });
    }

    pub(in super::super) fn command_copied(&mut self, done: bool, cx: &mut Context<Self>) {
        let word = match done {
            true => words::COMMAND_COPIED,
            false => words::NOT_COPIED,
        };
        self.say_on(Page::Processes, word, cx);
    }
}
