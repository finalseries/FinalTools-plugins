//! What is handed to others: as Markdown, which people can read and programs understand. All there is goes with it unless
//! the person takes something out, and nothing that is their own ever does.
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use gpui::prelude::*;
use gpui::{div, relative, rems, AnyElement, Context, FontWeight, Role, SharedString, Window};

use super::super::controls::{switch, Kind, Region};
use super::super::processes::popup::What;
use super::super::saying::Saying;
use super::super::view::{badge_of, words_of};
use super::super::{Page, Shell};
use super::model::Section;
use super::picture::{self, Picture};
use super::{markdown, Place};
use crate::performance::units;
use crate::processes::{copy, Snapshot};
use crate::source::Shown;
use crate::theme::color;
use crate::words::{self, Word};

/// Of a long text only the beginning is shown. All of it is copied.
const SHOWN: usize = 160;
/// From this width on, in lengths of the text, the text is beside what can be chosen.
const BESIDE: f32 = 46.;
const COPY: &str = "share-copy";

impl Shell {
    pub(in super::super) fn is_sharing(&self) -> bool {
        self.page == Page::Overview
            && self
                .processes
                .popup
                .as_ref()
                .is_some_and(|p| matches!(p.what, What::Share))
    }

    pub(super) fn open_share(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.overview.word = Saying::default();
        self.overview.programs = Shown::Reading;
        self.open_popup(What::Share, COPY.into(), window, cx);
        self.make_shared(cx);
        // What runs is only read from now on.
        self.read(window, cx);
    }

    /// Once the programs are there they stay as they are: the text is of one moment.
    pub(in super::super) fn share_programs(&mut self, now: Instant, cx: &mut Context<Self>) {
        if !self.is_sharing() || !matches!(self.overview.programs, Shown::Reading) {
            return;
        }
        let hub = self.reader.hub.as_ref();
        let read = hub.map_or(Shown::Reading, |hub| Snapshot::read(hub, now));
        // What they do is the difference between two readings: after the first one nothing is known of it.
        let is_first = |all: &Snapshot| {
            let mut each = all.all.iter().map(|p| p.of.processor);
            let is_read = each.clone().any(|p| matches!(p, Shown::Value(_)));
            !is_read && each.any(|p| p == Shown::Reading)
        };
        let is_done = match &read {
            Shown::Reading => false,
            Shown::Value(all) => !is_first(all),
            Shown::Unavailable(_) => true,
        };
        if is_done {
            self.overview.programs = read.map(Arc::new);
            self.make_shared(cx);
        }
    }

    fn markdown(&self, wanted: &[bool; Section::ALL.len()]) -> Option<String> {
        // Half of it would be taken for all there is.
        self.overview.inventory.as_ref()?;
        let readings = self.overview_readings()?;
        Some(markdown::text(&readings, wanted))
    }

    pub(super) fn make_shared(&mut self, cx: &mut Context<Self>) {
        if self.is_sharing() {
            let text = self.markdown(&self.overview.wanted);
            self.overview.text = text.map(Arc::from);
            cx.notify();
        }
    }

    /// Whether the programs are still being read, and are to be in it.
    fn waits_for_programs(&self) -> bool {
        let mut all = Section::ALL.iter().zip(self.overview.wanted);
        let is_wanted = all.any(|(of, is)| is && *of == Section::Running);
        is_wanted && matches!(self.overview.programs, Shown::Reading)
    }

    /// Why nothing can be shared now.
    fn cannot_share(&self) -> Option<SharedString> {
        match self.waits_for_programs() {
            true => Some(words::SYS_COLLECTING.text()),
            false => self.has_nothing(),
        }
    }

    fn has_nothing(&self) -> Option<SharedString> {
        if self.overview.text.is_none() {
            return Some(words::SYS_COLLECTING.text());
        }
        let is_none = !self.overview.wanted.contains(&true);
        is_none.then(|| words::SYS_PICK.text())
    }

    fn copy_markdown(&self, text: String) {
        let text = text.replace('\n', "\r\n");
        self.copy(move |_| copy::Copied {
            text,
            ..Default::default()
        });
    }

    fn copy_shared(&mut self, cx: &mut Context<Self>) {
        if self.cannot_share().is_none() {
            self.make_shared(cx);
            if let Some(text) = &self.overview.text {
                self.copy_markdown(text.to_string());
            }
        }
    }

    /// The usual key: what is open. Nothing of the person's own.
    pub(in super::super) fn copy_overview(&mut self, cx: &mut Context<Self>) {
        if self.is_sharing() {
            return self.copy_shared(cx);
        }
        let wanted = match self.overview.at {
            Place::Private => return,
            Place::Home => [true; Section::ALL.len()],
            Place::Of(section) => Section::ALL.map(|s| s == section),
        };
        match self.markdown(&wanted) {
            Some(text) => self.copy_markdown(text),
            None => self.say(words::SYS_COLLECTING, cx),
        }
    }

    /// Why there is no picture to be had now: it has only some of the sections.
    pub(super) fn cannot_draw(&self) -> Option<SharedString> {
        let all = Section::ALL.iter().zip(self.overview.wanted);
        let is_any = |(of, is): (&Section, bool)| is && picture::SHOWN.contains(of);
        let is_none = !all.into_iter().any(is_any);
        // It has none of the programs, and does not wait for them.
        let why = self.has_nothing();
        why.or(is_none.then(|| words::SYS_PICTURE_PICK.text()))
    }

    fn save_shared(&mut self, cx: &mut Context<Self>) {
        if self.overview.saving || self.cannot_share().is_some() {
            return;
        }
        self.make_shared(cx);
        let Some(text) = self.overview.text.clone() else {
            return;
        };
        let (file, saved) = (words::OVERVIEW_FILE, words::OVERVIEW_SAVED);
        self.store(
            file,
            saved,
            move |path| save(path, text.as_bytes(), "md"),
            cx,
        );
    }

    fn save_picture(&mut self, cx: &mut Context<Self>) {
        if self.overview.saving || self.cannot_draw().is_some() {
            return;
        }
        let Some(home) = self.overview_readings().map(|of| of.home()) else {
            return;
        };
        let time = crate::time::text(crate::system::local(crate::time::now()));
        let picture = Picture {
            home,
            other: words::SYS_MD_TITLE.text().into(),
            foot: words::SYS_PICTURE_BY.with(&[&time]).into(),
            colors: self.colors(),
            wanted: self.overview.wanted,
        };
        let language = lang::current();
        let draw = move |path| {
            let png = lang::with(language, || picture.png()).map_err(std::io::Error::other)?;
            save(path, &png, "png")
        };
        let (file, saved) = (words::SYS_PICTURE_FILE, words::SYS_PICTURE_SAVED);
        self.store(file, saved, draw, cx);
    }

    /// Asks where to, and says what became of it.
    fn store(
        &mut self,
        file: Word,
        saved: Word,
        write: impl FnOnce(PathBuf) -> std::io::Result<()> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let folder = std::env::var_os("USERPROFILE");
        let folder = folder.map(PathBuf::from).unwrap_or_default();
        let prompt = cx.prompt_for_new_path(&folder, Some(&file.text()));
        self.overview.saving = true;
        cx.spawn(async move |this, cx| {
            let word = match prompt.await {
                Ok(Ok(Some(path))) => {
                    let save = async move { write(path) };
                    match cx.background_spawn(save).await {
                        Ok(()) => saved.into(),
                        Err(_) => words::OVERVIEW_FAILED.into(),
                    }
                }
                Ok(Ok(None)) => Saying::default(),
                _ => words::OVERVIEW_FAILED.into(),
            };
            let _ = this.update(cx, |this, cx| {
                this.overview.saving = false;
                this.say_on(Page::Overview, word, cx);
            });
        })
        .detach();
    }

    pub(in super::super) fn share_view(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = self.colors();
        let wide = window.viewport_size().width / window.rem_size();
        let options = self.share_options(cx);
        let preview = (wide >= BESIDE).then(|| self.share_preview());
        div()
            .id("popup")
            .role(Role::Dialog)
            .aria_label(words::SYS_SHARE.text())
            .occlude()
            .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
            .w(rems(if preview.is_some() { 56. } else { 22. }))
            .max_w(relative(0.94))
            .h(rems(38.))
            .max_h(relative(0.94))
            .flex()
            .overflow_hidden()
            .rounded(rems(1.))
            .border_1()
            .border_color(color(match colors.contrast {
                true => colors.edge,
                false => colors.line,
            }))
            .bg(color(colors.card))
            .shadow_lg()
            .children(preview)
            .child(options)
            .into_any_element()
    }

    fn share_preview(&self) -> AnyElement {
        let colors = self.colors();
        let text = self.overview.text.as_deref().unwrap_or_default();
        let count = text.lines().count();
        let lines = text.lines().take(SHOWN).map(|line| {
            let (size, weight) = match line {
                l if l.starts_with("# ") => (1.05, FontWeight::BOLD),
                l if l.starts_with('#') => (0.8, FontWeight::BOLD),
                _ => (0.7, FontWeight::NORMAL),
            };
            div()
                .min_h(rems(1.1))
                .text_size(rems(size))
                .font_weight(weight)
                .when(line.starts_with("> "), |d| {
                    d.text_color(color(colors.faint))
                })
                .when(line.starts_with('|'), |d| d.truncate())
                .child(SharedString::from(line.to_owned()))
        });
        let more = (count > SHOWN).then(|| {
            div()
                .pt_2()
                .text_xs()
                .text_color(color(colors.faint))
                .child(words::SYS_MORE_LINES.with(&[&(count - SHOWN).to_string()]))
        });
        let empty = text.is_empty().then(|| {
            div()
                .text_color(color(colors.faint))
                .child(words::SYS_COLLECTING.text())
        });
        div()
            .id("share-text")
            .role(Role::Document)
            .aria_label(words::SYS_PREVIEW.text())
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .bg(color(colors.side))
            // What is in it is cut off straight, whatever it is in.
            .rounded_l(rems(0.95))
            .px(rems(1.5))
            .py(rems(1.25))
            .line_height(relative(1.5))
            .children(empty)
            .children(lines)
            .children(more)
            .into_any_element()
    }

    fn share_switch(&self, n: usize, of: Section, cx: &mut Context<Self>) -> AnyElement {
        let colors = self.colors();
        let is_on = self.overview.wanted[n];
        let (picture, tint) = of.picture();
        let face = div()
            .w_full()
            .flex()
            .items_center()
            .gap(rems(0.6))
            .px(rems(0.4))
            .py(rems(0.16))
            .rounded(rems(0.5))
            .hover(|d| d.bg(color(colors.hover)))
            .child(badge_of(picture, tint, 1.35))
            .child(div().flex_1().min_w_0().child(of.name().text()))
            .child(switch(is_on, colors));
        let name = format!("share-{}", of.key());
        let region = Some(Region::Popup);
        self.pressable(
            name.into(),
            Role::Switch,
            of.name().text(),
            region,
            cx,
            move |this, _, cx| {
                this.overview.wanted[n] ^= true;
                this.overview.word = Saying::default();
                this.make_shared(cx);
            },
        )
        .aria_toggled(is_on.into())
        .w_full()
        .flex_none()
        .child(face)
        .into_any_element()
    }

    fn share_options(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = self.colors();
        let faint = color(colors.faint);
        let is_all = !self.overview.wanted.contains(&false);
        let all = self.control(
            "share-all",
            match is_all {
                true => words::SYS_NONE,
                false => words::SYS_ALL,
            }
            .text(),
            Kind::Button,
            Some(Region::Popup),
            cx,
            move |this, _, cx| {
                this.overview.wanted.fill(!is_all);
                this.overview.word = Saying::default();
                this.make_shared(cx);
            },
        );
        let all_of_them = Section::ALL.into_iter().enumerate();
        let switches: Vec<_> = all_of_them
            .map(|(n, of)| self.share_switch(n, of, cx))
            .collect();
        let why = self.cannot_share();
        let size = self.overview.text.as_ref().filter(|_| why.is_none());
        let size = size.map(|text| {
            let lines = units::count(text.lines().count() as u64);
            words::SYS_LINES.with(&[&lines, &units::bytes(text.len() as f64)])
        });
        let about = match self.overview.word.is_empty() {
            false => Some(self.overview.word.text()),
            true => size.or(why.clone()),
        };
        let copy = match why.clone() {
            None => self
                .control(
                    COPY,
                    words::SYS_COPY_MD.text(),
                    Kind::Main,
                    Some(Region::Popup),
                    cx,
                    |this, _, cx| this.copy_shared(cx),
                )
                .into_any_element(),
            why => self
                .button_or_why(
                    COPY,
                    words::SYS_COPY_MD.text(),
                    why,
                    Region::Popup,
                    cx,
                    |_, _, _| {},
                )
                .into_any_element(),
        };
        let save = self.button_or_why(
            "share-save",
            words::OVERVIEW_SAVE.text(),
            why,
            Region::Popup,
            cx,
            |this, _, cx| this.save_shared(cx),
        );
        let picture = self.button_or_why(
            "share-picture",
            words::SYS_PICTURE.text(),
            self.cannot_draw(),
            Region::Popup,
            cx,
            |this, _, cx| this.save_picture(cx),
        );
        let close = self.button(
            "share-close",
            words::CLOSE.text(),
            Region::Popup,
            cx,
            |this, window, cx| {
                this.close_popup(window, cx);
            },
        );
        let title = div()
            .flex()
            .items_center()
            .justify_between()
            .pl(rems(0.4))
            .child(self.heading("share-title", words::SYS_SHARE.text()))
            .child(all);
        div()
            .flex_none()
            .w(rems(21.))
            .max_w_full()
            .h_full()
            .flex()
            .flex_col()
            .gap(rems(0.6))
            .p(rems(1.))
            .child(title)
            .child(
                div()
                    .id("share-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.processes.popup_scroll)
                    .flex()
                    .flex_col()
                    .children(switches),
            )
            .child(
                div()
                    .px(rems(0.4))
                    .text_xs()
                    .text_color(faint)
                    .child(words_of("share-privacy", words::OVERVIEW_PRIVACY.text())),
            )
            .child(
                div()
                    .px(rems(0.4))
                    .min_h(rems(1.2))
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .children(about.map(|about| words_of("share-about", about))),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .child(copy)
                    .child(save)
                    .child(picture)
                    .child(close),
            )
            .into_any_element()
    }
}

/// Windows has asked already whether a file of that name is to go. Not when its ending was left out.
pub(super) fn save(path: PathBuf, all: &[u8], ending: &str) -> std::io::Result<()> {
    if path.extension().is_some() {
        return std::fs::write(path, all);
    }
    let path = path.with_extension(ending);
    std::fs::File::create_new(path)?.write_all(all)
}
