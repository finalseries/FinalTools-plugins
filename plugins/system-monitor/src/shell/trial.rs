//! The page for tests: a source that can be made not to answer, a page that can be made to break down, and data that is
//! refused. It is where the pages of the modules to come will be.

mod all;

use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{div, Context, Window};

use super::view::words_of;
use super::{Letter, Shell};
use crate::diagnostics::{note, Event};
use crate::settings::{INTERVAL, SECONDS};
use crate::source::{Shown, Source};
use crate::trial::{now, say, wants};
use crate::words::{self, trial as own};

#[derive(Default)]
pub struct Page {
    source: Option<Source<u64>>,
    asked: Option<Instant>,
    pub fails: bool,
    /// The file that has it fail.
    is_there: bool,
    flooded: bool,
    broke: bool,
    all: all::All,
}

pub fn opened(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let mail = shell.mail.clone();
    let mut count = 0;
    shell.trial.source = Some(Source::new(
        move |_| {
            while wants("source-hangs") {
                std::thread::sleep(Duration::from_millis(50));
            }
            count += 1;
            Ok(count)
        },
        move || mail.send(Letter::Trial),
    ));
    window.on_next_frame(|window, _| {
        // The first frame is on its way; the second comes once it was shown.
        window.on_next_frame(|_, _| say("ready.txt", &now().to_string()));
        window.refresh();
    });
    if wants("quiet") {
        return;
    }
    let mail = shell.mail.clone();
    cx.spawn(async move |this, cx| {
        while this.upgrade().is_some() {
            mail.send(Letter::Trial);
            cx.background_executor()
                .timer(Duration::from_millis(50))
                .await;
        }
    })
    .detach();
}

/// Every 50 ms.
pub fn look(shell: &mut Shell, cx: &mut Context<Shell>) {
    let at = Instant::now();
    all::look(shell, at, cx);
    let interval = Duration::from_secs(SECONDS[shell.settings.value(INTERVAL)]);
    let trial = &mut shell.trial;
    let fails = wants("page-fails");
    if std::mem::replace(&mut trial.is_there, fails) != fails {
        trial.fails = fails;
        cx.notify();
    }
    if let Some(source) = &mut trial.source {
        if source.look(at) {
            let shown = match source.shown(at) {
                Shown::Value(count) => count.to_string(),
                other => format!("{other:?}"),
            };
            say("source.txt", &format!("{} {shown}", now()));
            cx.notify();
        }
        if trial.asked.is_none_or(|a| at >= a + interval) {
            // By the plan and not by when it was looked, so that the intervals do not grow.
            trial.asked = Some(match trial.asked {
                Some(a) if at < a + 2 * interval => a + interval,
                _ => at,
            });
            source.ask(at, interval);
        }
    }
    if wants("flood") && !std::mem::replace(&mut trial.flooded, true) {
        (0..80_000).for_each(|n| note(Event::Trial(n)));
        say("flooded.txt", "");
    }
    if wants("breaks") && !std::mem::replace(&mut trial.broke, true) {
        let place = std::env::var_os("SYSTEM_MONITOR_TRIAL").unwrap_or_default();
        let words = std::fs::read_to_string(std::path::Path::new(&place).join("breaks"));
        let words = words.unwrap_or_default();
        let _ = std::thread::spawn(move || panic!("{words}")).join();
        for event in [
            Event::PageFailed(0),
            Event::SettingsNotSaved(112),
            Event::SettingsNotRead(32),
            Event::FrameNotSaved(5),
            Event::MarkNotWritten(5),
            Event::SourceSilent(0),
        ] {
            note(event);
        }
        say("broke.txt", "");
    }
}

/// How long it took from the press until the page was there.
pub fn went(window: &Window, page: &'static str) {
    let from = Instant::now();
    window.on_next_frame(move |window, _| {
        window.on_next_frame(move |_, _| {
            say(
                "shown.txt",
                &format!("{page} {}", from.elapsed().as_millis()),
            );
        });
        window.refresh();
    });
}

impl Shell {
    pub(super) fn trial_page(&self, _: &mut Context<Self>) -> impl IntoElement {
        assert!(!self.trial.fails, "the page for tests was made to fail");
        let shown = match self.trial.source.as_ref().map(|s| s.shown(Instant::now())) {
            None | Some(Shown::Reading) => words::LOADING.text(),
            Some(Shown::Value(count)) => own::TRIAL_COUNT.with(&[&count.to_string()]),
            Some(Shown::Unavailable(_)) => words::UNAVAILABLE_WHY.with(&[&words::NO_ANSWER.text()]),
        };
        let refused = match self.elevated {
            true => own::TRIAL_REFUSED_WHAT,
            false => own::TRIAL_ADMINISTRATOR_WHAT,
        };
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                self.card()
                    .child(self.heading("trial-source", own::TRIAL_SOURCE.text()))
                    .child(words_of("trial-shown", shown)),
            )
            .child(
                self.card()
                    .child(self.heading("trial-refused", own::TRIAL_REFUSED.text()))
                    .child(words_of("trial-refused-what", refused.text())),
            )
    }
}
