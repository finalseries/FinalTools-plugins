//! The services that run in a process: beside its name, and one by one where it is looked at closer (SM-REQ-810 to 814). They
//! are no column, so nothing is sorted by them, found by them or copied with a row.

use std::sync::Arc;
use std::time::Instant;

use gpui::prelude::*;
use gpui::{div, rems, AnyElement, Bounds, Context, FontWeight, Pixels, SharedString, Window};

use super::super::controls::Region;
use super::super::services::{lacking, parts_of};
use super::super::view::words_of;
use super::super::Shell;
use super::closer::{place_in, Closer, FieldList, OneField};
use super::{Of, Processes};
use crate::metrics::identity::Identity;
use crate::processes::copy;
use crate::processes::field::State;
use crate::processes::table::Row;
use crate::services::{Key, Service};
use crate::source::Shown;
use crate::theme::color;
use crate::words;

/// The services of the one that is looked at closer, among the controls.
pub const SERVICES: &str = "closer-services";

const LISTED: FieldList = FieldList {
    least: 4.,
    name: SERVICES,
    title: words::SERVICES_OF_PROCESS,
    count: |this| this.services_of_closer().map_or(0, |all| all.len()),
    at: |this| {
        let closer = this.processes.closer.as_ref()?;
        let all = this.services_of_closer()?;
        // None of them is marked when the chosen one is gone.
        Some((place_of(closer, all).unwrap_or(all.len()), &closer.services))
    },
    go: |this, to| {
        let key = this
            .services_of_closer()
            .and_then(|all| all.get(to))
            .map(|of| of.key.clone());
        if let Some(closer) = &mut this.processes.closer {
            closer.service.replace(key);
            this.processes.moved.set(true);
        }
    },
    enter: Some(|this, _, window, cx| this.go_to_service_of_closer(window, cx)),
};

/// The one the keyboard was at may be somewhere else now. If it is gone, no other takes its place by itself. It is at the
/// first that was there as they were first shown.
fn place_of(closer: &Closer, all: &[Arc<Service>]) -> Option<usize> {
    let mut at = closer.service.borrow_mut();
    let key = match &*at {
        Some(key) => key,
        None => at.insert(all.first()?.key.clone()),
    };
    all.iter().position(|of| of.key == *key)
}

impl Processes {
    pub(in super::super) fn services_of(&self, id: &Identity) -> Option<&Arc<Vec<Arc<Service>>>> {
        self.hosted.as_ref().value()?.of(id)
    }

    /// Of a group it is not said which of its processes they are in.
    pub(super) fn services_of_row(&self, row: &Row) -> Option<&Arc<Vec<Arc<Service>>>> {
        match &row.of {
            Of::Process(of) => self.services_of(of.id()),
            Of::Group(_) => None,
        }
    }

    #[cfg(test)]
    pub fn search_field(&self) -> gpui::Entity<line_field::Field> {
        self.search.clone()
    }

    /// Why there is no list, unless it is only still to come.
    pub(in super::super) fn why_none(&self) -> Option<State> {
        lacking(&self.state).filter(|why| *why != State::Reading)
    }

    pub(in super::super) fn has_since(&self, since: Instant) -> bool {
        self.table.snapshot().is_some_and(|s| s.at >= since)
    }
}

impl Shell {
    pub(in super::super) fn forget_search(&mut self, cx: &mut Context<Self>) {
        self.processes.search.update(cx, |s, cx| s.set("", cx));
        self.processes.table.look_for(None, Instant::now());
        self.processes.counting = None;
    }

    /// Chooses that one wherever it is, and opens what is above it. Whether it is there.
    pub(in super::super) fn choose_process(
        &mut self,
        id: &Identity,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let is_there = self.processes.table.choose_one(id, Instant::now());
        if is_there {
            self.show_row();
            self.focus_on(super::LIST, window, cx);
            self.chose(cx);
        }
        is_there
    }

    fn services_of_closer(&self) -> Option<&Arc<Vec<Arc<Service>>>> {
        let closer = self.processes.closer.as_ref()?;
        match closer.has_ended() {
            true => None,
            false => self.processes.services_of(closer.of.id()),
        }
    }

    fn service_of_closer(&self) -> Option<&Arc<Service>> {
        let all = self.services_of_closer()?;
        all.get(place_of(self.processes.closer.as_ref()?, all)?)
    }

    /// Where the one the keyboard is at is in the window.
    pub(super) fn service_place(&self) -> Option<Bounds<Pixels>> {
        let (at, scroll) = (LISTED.at)(self)?;
        place_in(at, scroll)
    }

    fn go_to_service_of_closer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key: Option<Key> = self.service_of_closer().map(|of| of.key.clone());
        match key {
            Some(key) => self.go_to_service(key, window, cx),
            None => self.say(words::GO_TO_SERVICE_GONE.text(), cx),
        }
    }

    /// Its names, without what is the person's own in them (SM-REQ-837).
    pub(super) fn copy_service(&mut self, cx: &mut Context<Self>) {
        let Some(of) = self.service_of_closer() else {
            return self.say(words::NOT_COPIED_SERVICE_GONE.text(), cx);
        };
        let cell = parts_of(of);
        self.copy(move |names| copy::cell(&cell, names));
    }

    /// All services of the one that is looked at closer, as a list of its own.
    pub(super) fn services_view(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let closer = self.processes.closer.as_ref()?;
        let faint = color(self.colors().faint);
        let note = |id: &'static str, word: SharedString| {
            let note = div().flex_none().text_xs().text_color(faint);
            note.child(words_of(id, word)).into_any_element()
        };
        let Some(all) = self.services_of_closer() else {
            let word = match &self.processes.hosted {
                _ if closer.has_ended() => return None,
                Shown::Value(_) => words::SERVICES_OF_NONE.text(),
                other => {
                    let why = lacking(other)?.whole();
                    words::IS.with(&[&words::SERVICES_OF_PROCESS.text(), &why])
                }
            };
            return Some(note("closer-services-none", word));
        };
        let title = div()
            .flex_none()
            .font_weight(FontWeight::SEMIBOLD)
            .child(self.heading("closer-services-title", words::SERVICES_OF_PROCESS.text()));
        let go = self.button(
            "closer-service",
            words::GO_TO_SERVICE.text(),
            Region::Page,
            cx,
            |this, window, cx| this.go_to_service_of_closer(window, cx),
        );
        let fields = all.iter().enumerate().map(|(n, of)| OneField {
            key: format!("closer-service-{n}").into(),
            name: words::SERVICE_NTH.with(&[&(n + 1).to_string()]),
            what: None,
            value: parts_of(of),
            is_long: false,
        });
        let fields = self.fields_of(LISTED, fields.collect(), window, cx);
        // As long as what is in it, unless that is more than there is room for.
        let high = (all.len() as f32 * 3.).clamp(4., 12.);
        Some(
            div()
                .flex_none()
                .flex()
                .flex_col()
                .gap_1()
                .child(title)
                .child(note("closer-services-how", words::SERVICE_GO.text()))
                .child(div().flex().child(go))
                .child(div().h(rems(high)).flex().flex_col().children(fields))
                .into_any_element(),
        )
    }
}
