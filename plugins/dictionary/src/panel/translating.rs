//! The part of the panel that has passages translated. Nobody is asked before the person presses Enter; the program of whoever is
//! to be asked is started as soon as there is a passage, which tells its maker nothing of it, so that the first words come sooner.
//!
//! What was translated is kept as long as the process runs and nowhere else, so that going back to it costs nothing.

use std::collections::VecDeque;
use std::time::Duration;

use ai_line::api;
use ai_line::cli::{Live, Lost, Told};
use ai_line::who::Who;
use ft_plugin_guest::core::protocol::{Answer, FromPlugin, HttpOutcome, Method, MAX_PASTE};
use ft_plugin_guest::core::settings::Value;
use lang::{Spoken, Text};

use super::{keep, Job, Keeps, Page, Panel};
use crate::answer;
use crate::chosen::Chosen;
use crate::passage::{self, Way};
use crate::translate::{self, Ask, By, Into, Said, To};
use crate::view;

/// How long a passage is there before the program is started: the person may still be on the way to another keyword.
const STAY: Duration = Duration::from_millis(250);
/// Seconds an API has to answer.
const PATIENCE: u32 = 120;
/// Translations that are kept.
const MOST: usize = 30;
/// Passages one program is asked for before another takes its place: it reads all that was before again with each.
const ASKED: u32 = 6;

/// Why there is no translation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Fault {
    Lost(Lost),
    /// What its API says.
    Api(Spoken),
}

/// A program that runs.
struct Line {
    number: u32,
    who: Who,
    live: Box<dyn Live>,
    asked: u32,
}

/// A question that is being answered.
struct Running {
    ask: Ask,
    by: By,
    said: String,
}

/// An answer, as it came.
struct Done {
    said: String,
    /// It ended before all of it was said.
    cut: bool,
}

#[derive(Default)]
pub(super) struct Talk {
    /// Those whose program is on this computer, once somebody looked.
    programs: Option<Vec<Who>>,
    line: Option<Line>,
    number: u32,
    /// The program that did not get as far as a question. It is not started by itself again.
    broken: Option<Who>,
    running: Option<Running>,
    done: VecDeque<((Ask, By), Done)>,
    fault: Option<(Ask, By, Fault)>,
    /// Whom the person turned to after another failed, until the panel closes.
    instead: Option<By>,
    /// Which of the ways to put it is chosen.
    tone: usize,
    /// Enter was pressed on the row of the result list that said what it does.
    offered: bool,
}

/// What is known of the passage on show.
pub(crate) struct Shown {
    pub ask: Ask,
    pub by: By,
    pub said: Said,
    pub runs: bool,
    pub done: bool,
    pub cut: bool,
    pub fault: Option<Fault>,
    pub tone: usize,
    /// What the next language is, where there is one.
    pub next: Option<Into>,
    /// The passage may be one to put into the other direction.
    pub turns: bool,
    /// Who else can be asked.
    pub others: Vec<By>,
}

impl Panel {
    pub(super) fn chosen(&self) -> Chosen {
        Chosen::of(&self.kept)
    }

    fn programs(&mut self) -> Vec<Who> {
        let desktop = &self.desktop;
        let programs = self.talk.programs.get_or_insert_with(|| desktop.programs());
        programs.clone()
    }

    /// Looks again which programs there are: the person may have come from installing one.
    pub(super) fn look_for_programs(&mut self) {
        self.talk.programs = None;
        self.talk.broken = None;
        self.programs();
    }

    /// Who can be asked, and who is.
    pub(super) fn ways(&self) -> (Vec<By>, Option<By>) {
        let programs = self.talk.programs.as_deref().unwrap_or_default();
        let (chosen, instead) = (self.chosen(), self.talk.instead);
        let ways = chosen.ways(programs);
        let by = chosen.by(programs);
        // Its key may have been taken away since.
        let instead = instead.filter(|one| ways.contains(one));
        (ways, by.and(instead).or(by))
    }

    /// Who is asked while the person has chosen none.
    pub(super) fn first_way(&self) -> Option<By> {
        let programs = self.talk.programs.as_deref().unwrap_or_default();
        self.chosen().first(programs)
    }

    /// The person set a row of the settings that is about passages.
    pub(super) fn change_translating(
        &mut self,
        what: &str,
        whose: &str,
        value: &Value,
    ) -> Result<(), String> {
        let lang = self.lang;
        match (what, value) {
            ("translate", Value::On(on)) => self.kept.translate.on = Some(*on),
            ("own", Value::On(on)) => self.kept.translate.only_others = !on,
            ("by", value) => {
                let by = view::chosen_by(value).flatten();
                self.kept.translate.by = by.map(By::id);
                if let Some(by) = by {
                    // They know better.
                    self.kept.translate.out.retain(|who| *who != by.who());
                }
                (self.talk.instead, self.talk.broken) = (None, None);
            }
            ("key", Value::Text(key)) => {
                let (key, Some(who)) = (key.trim(), Who::of(whose)) else {
                    return Ok(());
                };
                let fault = api::key_fault(who, key).filter(|_| !key.is_empty());
                if let Some(fault) = fault {
                    return Err(lang.say(fault.zh, fault.en));
                }
                self.kept.translate.set_key(who, key);
            }
            ("usual", Value::On(on)) => {
                let Some(to) = To::of(whose) else {
                    return Ok(());
                };
                let mut usual = self.chosen().usual(lang);
                usual.retain(|one| *one != to);
                if *on {
                    usual.push(to);
                }
                if usual.is_empty() {
                    let text = lang.say("至少要留一种语言", "Keep at least one language");
                    return Err(text.into());
                }
                let usual = usual.into_iter().map(|to| to.id.into());
                self.kept.translate.usual = usual.collect();
            }
            _ => return Ok(()),
        }
        self.save();
        Ok(())
    }

    /// What the result list says of a text that is no word. The record may not have been told yet.
    pub(super) fn offer(&mut self, text: &str, copied: bool) -> Option<Answer> {
        let told = (self.keeps == Keeps::No).then(|| self.desktop.jotted());
        let mut chosen = told.flatten().unwrap_or_else(|| self.chosen());
        // From before there was a file with more in it.
        if self.keeps == Keeps::No && self.desktop.is_offline() && self.desktop.jotted().is_none() {
            chosen.on = false;
        }
        let way = if copied {
            passage::copied(text, self.lang, chosen.own)
        } else {
            passage::meant(text, self.lang)
        }?;
        if !chosen.on {
            return None;
        }
        let by = chosen.by(&self.programs());
        // To somebody who did not ask for it, this is no place to be told how it is set up.
        if by.is_none() && copied {
            return None;
        }
        let to = match way {
            Way::Home => To::own(self.lang),
            Way::Away => chosen.to(self.lang),
        };
        Some(answer::passage(to, by, self.lang))
    }

    /// `page`, or the passage its text is, where that is to be translated and there is somebody to do it.
    pub(super) fn or_passage(&self, text: &str, page: Page) -> Page {
        if self.ways().1.is_none() {
            return page;
        }
        let word = match &page {
            Page::Other(_) => None,
            // What may be a sentence as well as an expression.
            page if self.is_held(page) => Some(Box::new(page.clone())),
            _ => return page,
        };
        match passage::meant(text, self.lang) {
            Some(way) => Page::Passage {
                text: text.into(),
                way,
                word,
            },
            None => page,
        }
    }

    /// What is to be asked for the passage on show, and of whom.
    fn ask_for(&self) -> Option<(Ask, By)> {
        let Page::Passage { text, way, .. } = self.page() else {
            return None;
        };
        let to = match way {
            Way::Home => To::own(self.lang),
            Way::Away => self.chosen().to(self.lang),
        };
        let ask = Ask {
            text: text.clone(),
            way: *way,
            to,
            lang: self.lang,
        };
        Some((ask, self.ways().1?))
    }

    pub(super) fn shown(&self) -> Option<Shown> {
        let (ask, by) = self.ask_for()?;
        let running = self.talk.running.as_ref();
        let running = running.filter(|r| r.ask == ask && r.by == by);
        let key = (ask.clone(), by);
        let done = self.talk.done.iter().find(|(of, _)| *of == key);
        let done = done.map(|(_, done)| done);
        let said = running.map(|r| &r.said).or(done.map(|d| &d.said));
        let over = running.is_none() && done.is_some();
        let fault = self.talk.fault.as_ref();
        let fault = fault.filter(|(of, whose, _)| *of == ask && *whose == by);
        let said = said.map_or_else(Said::default, |said| {
            translate::read(ask.shape(), said, over)
        });
        Some(Shown {
            tone: self.talk.tone.min(said.texts.len().saturating_sub(1)),
            said,
            runs: running.is_some(),
            done: over,
            cut: over && done.is_some_and(|d| d.cut),
            fault: fault.map(|(_, _, fault)| fault.clone()),
            next: (ask.way == Way::Away)
                .then(|| self.chosen().next(self.lang))
                .flatten(),
            turns: passage::unsure(&ask.text, self.lang),
            others: self.ways().0.into_iter().filter(|one| *one != by).collect(),
            ask,
            by,
        })
    }

    /// Another text, or the panel is gone: nobody waits for what is being written.
    pub(super) fn drop_passage(&mut self) {
        // A program that is in the middle of it would finish it first.
        let fed = |by: By| matches!(by, By::Program(_));
        if self.talk.running.take().is_some_and(|r| fed(r.by)) {
            self.talk.line = None;
        }
        self.talk.tone = 0;
    }

    /// Ends the program, and with it what it was asked: nobody would answer that any more.
    fn end_line(&mut self) {
        self.talk.line = None;
        self.talk
            .running
            .take_if(|r| matches!(r.by, By::Program(_)));
    }

    pub(super) fn closed_passage(&mut self) {
        self.drop_passage();
        // The numbers go on: one that was let go of may still have something to tell.
        let Talk {
            programs,
            done,
            number,
            ..
        } = std::mem::take(&mut self.talk);
        self.talk = Talk {
            programs,
            done,
            number,
            ..Talk::default()
        };
    }

    pub(super) fn opened_passage(&mut self, offered: bool) {
        self.talk.offered = offered;
    }

    /// Enter that came along with the text. Whether it was to translate.
    pub(super) fn entered_passage(&mut self) -> bool {
        let offered = std::mem::take(&mut self.talk.offered);
        let goes = offered && matches!(self.page(), Page::Passage { .. });
        if goes {
            self.translate();
        }
        goes
    }

    /// Has the program ready that is to be asked, and ends one that is not.
    pub(super) fn tend_passage(&mut self) {
        let by = self.ways().1.filter(|_| self.open);
        let Some(By::Program(who)) = by else {
            self.end_line();
            return;
        };
        if self.talk.line.as_ref().is_some_and(|line| line.who != who) {
            self.end_line();
        }
        let wanted = matches!(self.page(), Page::Passage { .. });
        if wanted && self.talk.line.is_none() && self.talk.broken != Some(who) {
            self.start(who, STAY);
        }
    }

    fn start(&mut self, who: Who, wait: Duration) {
        self.talk.number = self.talk.number.wrapping_add(1);
        let number = self.talk.number;
        self.talk.line = Some(Line {
            number,
            who,
            live: self.desktop.start(number, who, wait),
            asked: 0,
        });
    }

    pub(super) fn translate(&mut self) {
        let Some((ask, by)) = self.ask_for() else {
            return;
        };
        let key = (ask, by);
        let running = self.talk.running.as_ref();
        let same = running.is_some_and(|r| r.ask == key.0 && r.by == by);
        if same || self.talk.done.iter().any(|(of, _)| *of == key) {
            return;
        }
        self.drop_passage();
        self.talk.fault = None;
        let question = key.0.question();
        match by {
            By::Program(who) => {
                self.talk.broken = None;
                let worn = |line: &Line| line.who != who || line.asked >= ASKED;
                if self.talk.line.as_ref().is_none_or(worn) {
                    self.start(who, Duration::ZERO);
                }
                if let Some(line) = &mut self.talk.line {
                    line.asked += 1;
                    line.live.ask(question, None);
                }
            }
            By::Key(who) => {
                let Some(own) = self.kept.translate.key(who).map(String::from) else {
                    return;
                };
                self.talk.line = None;
                let question = format!("{}\n\n{question}", translate::MANNER);
                let body = api::request(who, translate::model(who), &[], &question, None);
                let request = self.begin(Job::Translate(key.0.clone(), by));
                let http = FromPlugin::Http {
                    request,
                    method: Method::Post,
                    url: api::endpoint(who).into(),
                    headers: api::headers(who, &own),
                    wait: Some(PATIENCE),
                    after: None,
                };
                self.remote.send(&http, &body);
            }
        }
        self.talk.running = Some(Running {
            ask: key.0,
            by,
            said: String::new(),
        });
    }

    /// The translation on show once more, in other words.
    pub(super) fn translate_again(&mut self) {
        if let Some(key) = self.ask_for() {
            self.talk.done.retain(|(of, _)| *of != key);
            // It remembers what it said, and would say that again.
            self.end_line();
            self.translate();
        }
    }

    /// What program `number` tells. Whether it is still wanted.
    pub(super) fn told(&mut self, number: u32, told: Told) -> bool {
        let line = self.talk.line.as_ref();
        let Some(who) = line.filter(|l| l.number == number).map(|l| l.who) else {
            return false;
        };
        // What an API was asked meanwhile is none of its business.
        let own = |r: &Running| r.by == By::Program(who);
        let asked = self.talk.running.as_ref().is_some_and(own);
        match told {
            Told::Ready(_) | Told::Looking => return true,
            Told::Words(_) | Told::Done | Told::Cut if !asked => return true,
            Told::Words(words) => {
                if let Some(running) = &mut self.talk.running {
                    running.said.push_str(&words);
                }
            }
            Told::Done => self.finish(false),
            Told::Cut => self.finish(true),
            Told::Lost(why) => {
                self.talk.line = None;
                self.talk.broken = Some(who);
                if why == Lost::SignedOut && !self.kept.translate.out.contains(&who) {
                    self.kept.translate.out.push(who);
                    self.save();
                }
                // Nobody has waited for it yet: another is ready in its place, or Enter says what is wrong.
                match self.talk.running.take_if(|r| own(r)) {
                    Some(Running { ask, by, .. }) => {
                        // It is the one that was asked that failed, whoever would be the next.
                        self.talk.instead = Some(by);
                        self.talk.fault = Some((ask, by, Fault::Lost(why)));
                    }
                    None => self.tend_passage(),
                }
            }
        }
        self.draw();
        self.talk.line.is_some()
    }

    fn finish(&mut self, cut: bool) {
        let Some(Running { ask, by, said }) = self.talk.running.take() else {
            return;
        };
        if said.trim().is_empty() {
            let fault = Fault::Lost(Lost::Said(String::new()));
            self.talk.fault = Some((ask, by, fault));
        } else {
            if self.kept.translate.out.contains(&by.who()) {
                self.kept.translate.out.retain(|who| *who != by.who());
                self.save();
            }
            keep(&mut self.talk.done, (ask, by), Done { said, cut }, MOST);
        }
    }

    /// What an API answers, also when something else is on show by now: it is paid for.
    pub(super) fn translated(&mut self, ask: Ask, by: By, outcome: &HttpOutcome, body: &[u8]) {
        let who = by.who();
        let answer = match outcome {
            HttpOutcome::Response { status, .. } => {
                api::answer(who, translate::model(who), "", *status, body)
            }
            HttpOutcome::TooLarge => Err(Text::new(
                "译文太长了，收不下",
                "The translation was too large to receive.",
            )
            .into()),
            _ => {
                let name = who.name();
                // One language: the other is on the next line.
                Err(Spoken {
                    zh: format!("连不上 {name}，或等了两分钟还没有回答：检查网络后再试"),
                    en: format!("Couldn’t connect to {name}, or it didn’t answer within two minutes. Check your internet connection, then try again."),
                })
            }
        };
        let running = self.talk.running.as_ref();
        if running.is_some_and(|r| r.ask == ask && r.by == by) {
            self.talk.running = None;
        }
        match answer {
            Ok(turn) => {
                let done = Done {
                    said: turn.answer,
                    cut: turn.cut,
                };
                keep(&mut self.talk.done, (ask, by), done, MOST);
            }
            Err(why) => self.talk.fault = Some((ask, by, Fault::Api(why))),
        }
        self.draw();
    }

    /// Another way to put it.
    pub(super) fn choose_tone(&mut self, option: &str) {
        self.talk.tone = option.parse().unwrap_or_default();
    }

    /// An action of the page of a passage.
    pub(super) fn act_on_passage(&mut self, action: &str) {
        let Some(shown) = self.shown() else {
            return;
        };
        let text = shown.said.texts.get(shown.tone).cloned();
        let text = text.filter(|_| shown.tone < shown.said.whole);
        match (action, text) {
            ("translate", _) => self.translate(),
            ("anew", _) => self.translate_again(),
            ("give", Some(text)) if text.len() <= MAX_PASTE => {
                self.give(&text);
            }
            ("give" | "take", Some(text)) => self.copy(&text, ""),
            ("next", _) => {
                if let Some(next) = shown.next {
                    self.kept.translate.to = next.id.into();
                    self.save();
                    let asked = shown.runs || shown.done;
                    self.drop_passage();
                    if asked {
                        self.translate();
                    }
                }
            }
            ("turn", _) => {
                self.drop_passage();
                if let Page::Passage { way, .. } = self.over.last_mut().unwrap_or(&mut self.page) {
                    *way = match way {
                        Way::Home => Way::Away,
                        Way::Away => Way::Home,
                    };
                }
                if shown.runs || shown.done {
                    self.translate();
                }
            }
            ("youdao", _) => {
                if let Page::Passage {
                    word: Some(word), ..
                } = self.page()
                {
                    let word = (**word).clone();
                    self.go(word, true);
                }
            }
            _ => {
                let by = action.strip_prefix("by.").and_then(By::of);
                if let Some(by) = by.filter(|by| shown.others.contains(by)) {
                    self.drop_passage();
                    self.talk.instead = Some(by);
                    self.translate();
                }
            }
        }
    }

    /// What was set may have made a passage of the text, or none.
    pub(super) fn read_anew(&mut self) {
        if self.open {
            self.typed(self.text.clone());
        }
    }
}
