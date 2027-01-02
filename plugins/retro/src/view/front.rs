//! ES-DE as what the panel shows, for whoever chose it in the settings: its own window, with the person's own theme and
//! settings, stands in ours. The keyboard goes there. This is what is seen until it is there, and when it does not come.

use std::path::PathBuf;
use std::time::Duration;

use ft_plugin_guest::core::protocol::Level;
use ft_plugin_guest::core::ui::{Action, Kind, Node, Tree};
use ft_plugin_guest::Remote;
use gpui::prelude::*;
use gpui::{div, px, Context, FontWeight, Task, Window};
use lang::tr;
use own_window::hosted::{Stand, LARGE};

use super::parts::{main, other, On};
use crate::app::{ask, Ask};
use crate::esde::Lean;
use crate::inside::{Inside, Nest, News, Start};
use crate::kept::{Folder, Front};
use crate::mail::Mail;

/// The button on FinalTools' bar. Here it would lie over ES-DE, which fills all of the panel.
pub const FRIENDS: &str = "friends";
/// How often it is looked whether the panel can be seen.
const LOOKS: Duration = Duration::from_millis(60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// It begins as soon as the panel is seen, which says how large it is to be.
    Waits,
    Begins,
    Here,
    /// The panel was put away, and it is there again as soon as that is seen.
    Asleep,
    Failed,
}

pub struct Desk {
    remote: Remote,
    /// Our window, and the place in it. None when Windows did not let it have another in it.
    stand: Option<(Stand, Nest)>,
    folder: Folder,
    program: PathBuf,
    inside: Option<Inside>,
    /// Which of them it is, for what an earlier one still says.
    number: usize,
    news: Mail<(usize, News)>,
    state: State,
    seen: bool,
    _tasks: [Task<()>; 2],
}

impl Desk {
    pub fn new(
        remote: Remote,
        stand: Option<Stand>,
        program: PathBuf,
        cx: &mut Context<Self>,
    ) -> Desk {
        let stand = stand.and_then(|s| Some((s.clone(), Nest::new(s.handle())?)));
        let news = Mail::default();
        let letters: Mail<(usize, News)> = news.clone();
        let hears = cx.spawn(async move |desk, cx| loop {
            let (number, said) = letters.next().await;
            if desk.update(cx, |d, cx| d.hear(number, said, cx)).is_err() {
                return;
            }
        });
        let looks = cx.spawn(async move |desk, cx| loop {
            if desk.update(cx, |d, cx| d.look(cx)).is_err() {
                return;
            }
            cx.background_executor().timer(LOOKS).await;
        });
        Desk {
            folder: Folder::new(remote.data_dir()),
            remote,
            stand,
            program,
            inside: None,
            number: 0,
            news,
            state: State::Waits,
            seen: false,
            _tasks: [hears, looks],
        }
    }

    /// Tells FinalTools that this window is the panel. Whether it can be.
    pub fn stand(&self) -> bool {
        let Some((stand, _)) = &self.stand else {
            return false;
        };
        let kind = Kind::Window {
            window: stand.handle(),
            height: LARGE.1 as u32,
            back: false,
            keys: false,
            action: self.remote.takes_bar().then(|| Action {
                id: FRIENDS.into(),
                label: tr!("和朋友联机", "Play with a Friend").into(),
                shortcut: String::new(),
                enabled: true,
                danger: false,
            }),
        };
        let id = "window".into();
        self.remote.ui(Tree {
            root: Node { id, kind },
        });
        true
    }

    /// Its window is out of ours after this.
    pub fn close(&mut self) {
        self.inside = None;
    }

    /// Something else is the panel next. Without a window of ES-DE in it the keyboard is FinalTools' again.
    pub fn hand_back(&mut self) -> Remote {
        self.close();
        if let Some((stand, _)) = &self.stand {
            stand.activate(false);
        }
        self.remote.clone()
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        let Some((_, nest)) = &self.stand else {
            return;
        };
        let nest = nest.clone();
        let seen = nest.is_seen();
        let was = std::mem::replace(&mut self.seen, seen);
        let comes = seen && !was;
        match self.state {
            State::Waits if seen => {
                self.number += 1;
                let (number, news) = (self.number, self.news.clone());
                let tell = move |said| news.send((number, said));
                let folder = self.folder.clone();
                // For the settings, which show what there is to choose from. The next one may do when this cannot be written.
                let shows = move |picture| drop(folder.put_es_de(&picture));
                let (program, home) = (self.program.clone(), self.folder.es_de_home());
                let start = move || Start {
                    lean: Lean::make(&program, &home),
                    program,
                };
                self.inside = Some(Inside::start(start, nest, shows, tell));
                self.state = State::Begins;
                cx.notify();
            }
            // A game was played, or something else was in front.
            State::Here if comes => self.keyboard(cx),
            _ => {}
        }
    }

    fn hear(&mut self, number: usize, said: News, cx: &mut Context<Self>) {
        if number != self.number {
            return;
        }
        match said {
            News::Here => {
                self.state = State::Here;
                if self.seen {
                    self.keyboard(cx);
                }
            }
            News::Asleep => self.state = State::Asleep,
            News::Away => {
                self.inside = None;
                self.state = State::Waits;
            }
            News::Ended => {
                self.inside = None;
                if let Some((stand, _)) = &self.stand {
                    stand.activate(false);
                }
                self.remote.front();
                self.remote.close();
            }
            News::Failed => {
                self.inside = None;
                self.state = State::Failed;
            }
        }
        cx.notify();
    }

    /// What the person types is for it now. The window is told at once, and this is in the middle of it.
    fn keyboard(&self, cx: &mut Context<Self>) {
        let Some((stand, nest)) = self.stand.clone() else {
            return;
        };
        if cfg!(test) {
            // The keyboard is the person's who has the test run.
            return;
        }
        cx.spawn(async move |_, _| {
            stand.activate(true);
            nest.pass_keys();
        })
        .detach();
    }

    fn again(&mut self, cx: &mut Context<Self>) {
        self.state = State::Waits;
        cx.notify();
    }

    fn wall(&mut self) {
        if self.folder.set_front(Front::Wall).is_err() {
            let words = tr!(
                "没能记下这个选择，下次还会打开 ES-DE",
                "Couldn’t save this choice. ES-DE will open again next time."
            );
            self.remote.notify(words, Level::Warning);
        }
        // The wall comes now, whatever could be written down.
        ask(Ask::Wall(self.remote.clone()));
    }
}

impl Render for Desk {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let failed = self.state == State::Failed;
        let words = match self.state {
            State::Failed => tr!("没能打开 ES-DE", "Couldn’t open ES-DE"),
            // It is there before it could be read.
            State::Asleep => "",
            _ => tr!("正在打开 ES-DE…", "Opening ES-DE…"),
        };
        let all = div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(22.))
            .bg(gpui::black())
            .text_color(gpui::white().opacity(0.9))
            .text_size(px(if failed { 22. } else { 15. }))
            .when(failed, |d| d.font_weight(FontWeight::SEMIBOLD))
            .child(words)
            .when(failed, |d| {
                let again = main("again", "again", tr!("再试一次", "Try Again"), On::Game)
                    .on_click(cx.listener(|d, _, _, cx| d.again(cx)));
                let wall = other(
                    "wall",
                    "grid",
                    Some(tr!("用照片墙", "Use Photo Wall").into()),
                    On::Game,
                )
                .on_click(cx.listener(|d, _, _, _| d.wall()));
                d.child(div().flex().gap(px(12.)).child(again).child(wall))
            });
        match &self.stand {
            Some((stand, _)) => stand.comes(all).into_any_element(),
            None => all.into_any_element(),
        }
    }
}
