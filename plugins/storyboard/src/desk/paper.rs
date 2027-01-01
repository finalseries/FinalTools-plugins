//! What is written on the paper itself where it is handed over: the work, the scene, and the numbers of the shots.

use gpui::{anchored, deferred, AnyElement, Entity, Focusable, Subscription};

use lang::Text;

use super::bars::{icon, tip};
use super::cards::card_body;
use super::words::{Field, Said};
use super::*;
use crate::board::FIRST;
use crate::sheet::{Entry, Sheet, Spot};
use crate::{icons, theme};

/// The longest name of a work and of a scene.
const LONG: (usize, usize) = (40, 20);

/// Something on the paper that is being written.
pub(super) struct Writes {
    what: Entry,
    field: Entity<Field>,
    /// What was there before, for [`Desk::unwrite`].
    was: (String, String, usize),
    _told: Subscription,
}

/// What the box says as long as there is nothing in it. A number is always there.
fn hint(what: Entry) -> Option<Text> {
    match what {
        Entry::Film => Some(Text::new("这部片叫什么", "Name of the film")),
        Entry::Scene => Some(Text::new(
            "例如 3，不写就留空",
            "Such as 3, or leave it empty",
        )),
        Entry::Number(_) => None,
    }
}

impl Desk {
    pub(super) fn paper_hint(&self) -> Option<(Entity<Field>, Text)> {
        let (what, field) = self.writes_on_paper()?;
        Some((field, hint(what)?))
    }

    fn entry(&self, what: Entry) -> String {
        match what {
            Entry::Film => self.board.film.clone(),
            Entry::Scene => self.board.scene.clone(),
            Entry::Number(shot) => self.board.number(shot).to_string(),
        }
    }

    pub(super) fn write_on_paper(
        &mut self,
        what: Entry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hint = hint(what).map_or("", Text::s);
        let text = self.entry(what);
        let field = cx.new(|cx| {
            let mut field = Field::new(hint, 14., None, cx);
            field.set(&text, cx);
            field.select_all(cx);
            field
        });
        let told = cx.subscribe_in(&field, window, |desk, field, said, window, cx| match said {
            Said::Changed => {
                let text = field.read(cx).text().to_string();
                desk.wrote(&text, cx);
            }
            Said::Enter => desk.end_paper(window, cx),
            _ => {}
        });
        window.focus(&field.focus_handle(cx), cx);
        let board = &self.board;
        let was = (board.film.clone(), board.scene.clone(), board.before);
        if let Some(give) = &mut self.give {
            give.writes = Some(Writes {
                what,
                field,
                was,
                _told: told,
            });
        }
        cx.notify();
    }

    /// It is on the paper as soon as it is typed.
    fn wrote(&mut self, text: &str, cx: &mut Context<Self>) {
        let Some((what, field)) = self.writes_on_paper() else {
            return;
        };
        let most = |most| text.chars().take(most).collect::<String>();
        let short = match what {
            Entry::Film => most(LONG.0),
            Entry::Scene => most(LONG.1),
            Entry::Number(_) => text.into(),
        };
        if short != text {
            // It says once more that it has changed.
            return field.update(cx, |f, cx| {
                f.set(&short, cx);
                cx.emit(Said::Changed);
            });
        }
        let short = short.trim().to_string();
        let board = &mut self.board;
        let was = (board.film.clone(), board.scene.clone(), board.before);
        match what {
            Entry::Film => board.film = short,
            Entry::Scene => board.scene = short,
            Entry::Number(shot) => {
                // Half a number is not one yet.
                if let Ok(number) = short.parse::<usize>() {
                    board.renumber(shot, number);
                }
            }
        }
        if was != (board.film.clone(), board.scene.clone(), board.before) {
            self.changed(cx);
        }
    }

    fn writes_on_paper(&self) -> Option<(Entry, Entity<Field>)> {
        let writes = self.give.as_ref()?.writes.as_ref()?;
        Some((writes.what, writes.field.clone()))
    }

    /// The next number, or the one before.
    fn count_on_paper(&mut self, more: bool, cx: &mut Context<Self>) {
        if let Some((Entry::Number(shot), field)) = self.writes_on_paper() {
            let now = self.board.number(shot);
            let to = if more { now + 1 } else { now - 1 };
            self.board.renumber(shot, to);
            let text = self.board.number(shot).to_string();
            field.update(cx, |f, cx| {
                f.set(&text, cx);
                f.select_all(cx);
            });
            self.changed(cx);
        }
    }

    pub(super) fn end_paper(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(give) = &mut self.give {
            give.writes = None;
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// The keys while something is written there. True when it was one of them.
    pub(super) fn paper_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(writes) = self.give.as_ref().and_then(|g| g.writes.as_ref()) else {
            return false;
        };
        match key {
            "escape" => {
                let was = writes.was.clone();
                let board = &mut self.board;
                if was != (board.film.clone(), board.scene.clone(), board.before) {
                    (board.film, board.scene, board.before) = was;
                    self.changed(cx);
                }
                self.end_paper(window, cx);
            }
            "up" => self.count_on_paper(true, cx),
            "down" => self.count_on_paper(false, cx),
            _ => return false,
        }
        true
    }

    /// The places on a sheet that is `k` times as large, and the box of the one that is written.
    pub(super) fn paper_spots(
        &self,
        sheet: &Sheet,
        k: f32,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        // What a place is for would lie on the box.
        let writes = self.writes_on_paper().is_some();
        let spots = sheet.spots.iter().map(|Spot { what, at, empty }| {
            let what = *what;
            let (id, name, says) = match what {
                Entry::Film => (0, tr!("＋ 作品", "+ Film"), tr!("改作品", "Change Film")),
                Entry::Scene => (1, tr!("＋ 场次", "+ Scene"), tr!("改场次", "Change Scene")),
                Entry::Number(shot) => (shot * 2 + 2, "", tr!("改镜号", "Change Shot Number")),
            };
            // The two pictures of a shot have one number, but two places.
            let id = ("spot", id * 4000 + at.x as usize);
            let button = self.button(id, cx, move |desk, _, window, cx| {
                desk.write_on_paper(what, window, cx);
            });
            button
                .absolute()
                .left(px(at.x * k))
                .top(px(at.y * k))
                .w(px(at.w * k))
                .h(px(at.h * k))
                .rounded(px(5.))
                .cursor(gpui::CursorStyle::IBeam)
                .hover(|d| d.bg(theme::accent().opacity(0.12)))
                .when(!writes, |d| d.tooltip(tip(says)))
                .when(*empty, |d| {
                    let d = d.text_size(px((13. * k).max(10.)));
                    d.text_color(gpui::rgb(0x77777e)).child(name)
                })
                .into_any_element()
        });
        let mut all: Vec<_> = spots.collect();
        all.extend(self.paper_box(sheet, k, cx));
        all
    }

    fn paper_box(&self, sheet: &Sheet, k: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        let writes = self.give.as_ref()?.writes.as_ref()?;
        let at = sheet.spots.iter().find(|s| s.what == writes.what)?.at;
        let field = |wide: f32| {
            div()
                .w(px(wide))
                .h(px(36.))
                .px(px(10.))
                .py(px(8.))
                .rounded(px(10.))
                .border_1()
                .border_color(theme::accent())
                .bg(theme::well())
                .child(writes.field.clone())
        };
        let row = div().flex().items_center().gap(px(8.));
        let inside = match writes.what {
            Entry::Number(shot) => {
                let step =
                    |data, says: &'static str, more: bool, can: bool, cx: &mut Context<Self>| {
                        let color = if can { theme::text() } else { theme::pale() };
                        self.button(says, cx, move |desk, _, _, cx| {
                            desk.count_on_paper(more, cx)
                        })
                        .size(px(36.))
                        .rounded(px(12.))
                        .hover(|d| d.bg(theme::hover()))
                        .tooltip(tip(says))
                        .child(icon(data, color))
                    };
                let number = self.board.number(shot);
                let less = step(
                    icons::LESS,
                    tr!("小一号", "One Lower"),
                    false,
                    number > shot + 1,
                    cx,
                );
                let more = step(
                    icons::ADD,
                    tr!("大一号", "One Higher"),
                    true,
                    number < FIRST + shot,
                    cx,
                );
                let says = div().pt(px(6.)).text_size(px(12.)).text_center();
                let says = says
                    .text_color(theme::faint())
                    .child(tr!("前后的镜号跟着排", "The other shot numbers follow"));
                let row = row.child(less).child(field(72.).text_center()).child(more);
                div().child(row).child(says)
            }
            Entry::Film => row.child(tr!("作品", "Film")).child(field(240.)),
            Entry::Scene => row.child(tr!("场次", "Scene")).child(field(240.)),
        };
        let card = card_body()
            .id("paper box")
            .p(px(10.))
            .on_mouse_down_out(cx.listener(|desk, _, window, cx| desk.end_paper(window, cx)))
            .child(inside);
        let card = anchored().snap_to_window_with_margin(px(12.)).child(card);
        let card = div()
            .absolute()
            .left(px(at.x * k - 8.))
            .top(px((at.y + at.h) * k + 6.))
            .child(deferred(card));
        Some(card.into_any_element())
    }
}
