//! The window: what is to be sent above, and the devices to send it to below. A page for the settings and one for a device's
//! address take its place for as long as they are needed.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    canvas, div, img, linear_color_stop, linear_gradient, point, px, rgba, uniform_list, Animation,
    AnimationExt, AnyElement, App, ClickEvent, Context, DispatchPhase, Div, Entity, ExternalPaths,
    FocusHandle, FontWeight, KeyDownEvent, MouseMoveEvent, ObjectFit, PathBuilder,
    PathPromptOptions, Pixels, PlatformInput, Point, Role, ScrollHandle, SharedString, Stateful,
    Subscription, Task, Toggled, UniformListScrollHandle, Window, WindowControlArea,
};

use super::field::{Field, Said};
use super::parts::*;
use super::pictures::{Picture, Pictures};
use super::{theme, Queue, Say};
use crate::proto::size;
use crate::scene::{Act, Board, Meeting, Peer, PeerState, Pick};

pub const WIDE: f32 = 440.;
pub const HIGH: f32 = 544.;
/// Between the edge and what is in the window.
const SIDE: f32 = 16.;
/// A device among others.
const PEER: f32 = 94.;
const DISC: f32 = 56.;
/// The box for a PIN.
const PIN: f32 = 232.;
/// More files than these are a list.
const TILES: usize = 6;
/// The picture in a list.
const SMALL: f32 = 28.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Main,
    Settings,
    Address,
}

/// The chosen files, held by the pointer.
struct Carried;

struct Ghost {
    picture: Option<Picture>,
    count: usize,
    at: Point<Pixels>,
}

pub struct BoardView {
    pub board: Board,
    pub picks: Arc<Vec<Pick>>,
    pub page: Page,
    say: Say,
    closed: Rc<Cell<u64>>,
    focus: FocusHandle,
    pub words: Entity<Field>,
    pub address: Entity<Field>,
    pub name: Entity<Field>,
    pub pin: Entity<Field>,
    /// The transfer the PIN is typed for.
    pin_of: Option<u64>,
    /// What the window itself has to say.
    own_note: Option<&'static str>,
    pictures: Pictures,
    row: ScrollHandle,
    list: UniformListScrollHandle,
    _heard: Vec<Subscription>,
    _arriving: Task<()>,
}

fn part(part: f32) -> String {
    format!("{:.0}%", (part * 100.).floor())
}

fn bold(size: f32, line: f32) -> Div {
    div()
        .text_size(px(size))
        .line_height(px(line))
        .font_weight(FontWeight::SEMIBOLD)
}

fn small(size: f32, line: f32) -> Div {
    div()
        .text_size(px(size))
        .line_height(px(line))
        .text_color(theme::ink2())
}

/// `42 个项目 · 181 MB`
fn about(pick: &Pick) -> String {
    match pick.files {
        Some(files) => format!("{files} 个项目 · {}", size(pick.size)),
        None => size(pick.size),
    }
}

impl BoardView {
    pub fn new(
        board: Board,
        picks: Arc<Vec<Pick>>,
        say: Say,
        closed: Rc<Cell<u64>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> BoardView {
        let words = cx.new(|cx| Field::new("拖入文件，或输入文字", 17., Some(26.), cx));
        let address = cx.new(|cx| Field::new("例如 192.168.1.20", 15., None, cx));
        let name = cx.new(|cx| Field::new("电脑的名称", 13., None, cx));
        let pin = cx.new(|cx| Field::new("输入 PIN", 15., None, cx));
        words.update(cx, |f, cx| f.set(&board.words.1, cx));
        name.update(cx, |f, cx| f.set(&board.alias, cx));
        let heard = vec![
            cx.subscribe_in(&words, window, |view, _, said, window, cx| {
                view.own_note = None;
                match said {
                    Said::Changed => {
                        let text = view.words.read(cx).text().to_owned();
                        (view.say)(Act::Words(text));
                    }
                    Said::Files(paths) => view.take(paths, window, cx),
                    Said::Full => view.own_note = Some("这段文字太长了，请存成文件再发。"),
                    Said::Enter => {}
                }
                cx.notify();
            }),
            cx.subscribe_in(&address, window, |view, _, said, _, cx| {
                if *said == Said::Enter {
                    view.meet(cx);
                }
                cx.notify();
            }),
            cx.subscribe_in(&name, window, |view, _, said, _, cx| {
                if *said == Said::Enter {
                    view.rename(cx);
                }
            }),
            cx.subscribe_in(&pin, window, |view, _, said, _, cx| {
                if *said == Said::Enter {
                    view.give_pin(cx);
                }
                cx.notify();
            }),
        ];
        let came = Queue::new();
        let pictures = Pictures::new(came.clone());
        let arriving = cx.spawn(async move |view, cx| {
            while let Some((of, picture)) = came.next().await {
                let kept = view.update(cx, |view: &mut BoardView, cx| {
                    view.pictures.came(of, picture);
                    cx.notify();
                });
                if kept.is_err() {
                    return;
                }
            }
        });
        BoardView {
            board,
            picks,
            page: Page::Main,
            say,
            closed,
            focus: cx.focus_handle(),
            words,
            address,
            name,
            pin,
            pin_of: None,
            own_note: None,
            pictures,
            row: ScrollHandle::new(),
            list: UniformListScrollHandle::new(),
            _heard: heard,
            _arriving: arriving,
        }
    }

    /// The keyboard is where one types.
    pub fn begin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settle(window, cx);
        if self.pin_of.is_none() {
            self.home(window, cx);
        }
    }

    fn home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = match self.picks.is_empty() {
            true => self.words.read(cx).focus(),
            false => self.focus.clone(),
        };
        window.focus(&focus, cx);
    }

    pub fn told(&mut self, board: Board, window: &mut Window, cx: &mut Context<Self>) {
        let old = std::mem::replace(&mut self.board, board);
        if old.words.0 != self.board.words.0 {
            let words = self.board.words.1.clone();
            self.words.update(cx, |f, cx| f.set(&words, cx));
        }
        if old.alias != self.board.alias {
            let alias = self.board.alias.clone();
            self.name.update(cx, |f, cx| f.set(&alias, cx));
        }
        let met = matches!(self.board.meeting, Meeting::Met(_));
        if met && old.meeting != self.board.meeting && self.page == Page::Address {
            self.address.update(cx, |f, cx| f.set("", cx));
            self.turn(Page::Main, window, cx);
        }
        self.settle(window, cx);
        cx.notify();
    }

    pub fn chosen(&mut self, picks: Arc<Vec<Pick>>, window: &mut Window, cx: &mut Context<Self>) {
        let was = self.picks.is_empty();
        let there: std::collections::HashSet<u64> = picks.iter().map(|p| p.id).collect();
        for image in self.pictures.keep(|id| there.contains(&id)) {
            let _ = window.drop_image(image);
        }
        self.picks = picks;
        if was != self.picks.is_empty() && self.page == Page::Main {
            self.home(window, cx);
        }
        cx.notify();
    }

    /// The box for a PIN is there as long as a device waits for one.
    fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let asks = |p: &Peer| match p.state {
            PeerState::Pin { id, .. } => Some(id),
            _ => None,
        };
        let now = self.board.peers.iter().find_map(asks);
        if now == self.pin_of {
            return;
        }
        let had = self.pin_of.is_some();
        self.pin_of = now;
        self.pin.update(cx, |f, cx| f.set("", cx));
        if now.is_some() {
            self.page = Page::Main;
            let focus = self.pin.read(cx).focus();
            window.focus(&focus, cx);
        } else if had {
            self.home(window, cx);
        }
    }

    fn turn(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.rename(cx);
        self.page = page;
        match page {
            Page::Main => self.home(window, cx),
            Page::Settings => window.focus(&self.focus, cx),
            Page::Address => {
                let focus = self.address.read(cx).focus();
                window.focus(&focus, cx);
            }
        }
        cx.notify();
    }

    fn rename(&mut self, cx: &mut Context<Self>) {
        let name = self.name.read(cx).text().to_owned();
        if name != self.board.alias {
            (self.say)(Act::Name(name));
        }
    }

    fn meet(&mut self, cx: &mut Context<Self>) {
        let address = self.address.read(cx).text().to_owned();
        if !address.trim().is_empty() && self.board.meeting != Meeting::Asking {
            (self.say)(Act::Meet(address));
        }
    }

    fn give_pin(&mut self, cx: &mut Context<Self>) {
        let pin = self.pin.read(cx).text().trim().to_owned();
        if let Some(id) = self.pin_of.filter(|_| !pin.is_empty()) {
            (self.say)(Act::Pin(id, pin));
        }
    }

    /// The last thing that is done.
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        self.rename(cx);
        self.closed.set(self.board.raised);
        (self.say)(Act::Closed);
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave(cx);
        window.remove_window();
    }

    fn take(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        // What cannot be written cannot be said.
        let paths = paths.iter().filter(|p| p.to_str().is_some());
        (self.say)(Act::Take(paths.cloned().collect()));
        if self.page != Page::Main {
            self.turn(Page::Main, window, cx);
        }
    }

    fn choose(&mut self, folder: bool, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: !folder,
            directories: folder,
            multiple: true,
            prompt: None,
        });
        cx.spawn(async move |view, cx| {
            if let Ok(Ok(Some(paths))) = chosen.await {
                let _ = view.update(cx, |view, _| (view.say)(Act::Take(paths)));
            }
        })
        .detach();
    }

    fn choose_place(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |view, cx| {
            if let Ok(Ok(Some(mut paths))) = chosen.await {
                let place = paths.pop();
                let _ = view.update(cx, |view, _| (view.say)(Act::Folder(place)));
            }
        })
        .detach();
    }

    /// Whether there is something to be sent.
    fn ready(&self, cx: &App) -> bool {
        !self.picks.is_empty() || !self.words.read(cx).text().trim().is_empty()
    }

    /// What a press on a device does.
    fn press(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(peer) = self.board.peers.iter().find(|p| p.id == id) else {
            return;
        };
        match &peer.state {
            PeerState::Waiting(id) | PeerState::Moving { id, .. } | PeerState::Pin { id, .. } => {
                (self.say)(Act::Cancel(*id));
            }
            PeerState::Failed { id, .. } => (self.say)(Act::Again(*id)),
            PeerState::Idle | PeerState::Done if self.ready(cx) => (self.say)(Act::Send(id)),
            PeerState::Idle | PeerState::Done => {}
        }
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        let (ctrl, shift) = (k.modifiers.control, k.modifiers.shift);
        if k.modifiers.alt || k.modifiers.platform {
            return;
        }
        match (ctrl, k.key.as_str()) {
            (false, "tab") if shift => window.focus_prev(cx),
            (false, "tab") => window.focus_next(cx),
            (false, "escape") => match (self.pin_of, self.page) {
                (Some(id), Page::Main) => (self.say)(Act::Cancel(id)),
                (_, Page::Main) => self.close(window, cx),
                (_, Page::Address) => self.turn(Page::Settings, window, cx),
                (_, Page::Settings) => self.turn(Page::Main, window, cx),
            },
            (true, "w") => self.close(window, cx),
            (true, "o") => self.choose(shift, cx),
            (true, "r") => (self.say)(Act::Look),
            (true, "enter") if self.page == Page::Main => {
                if let [Peer { id, state, .. }] = self.board.peers.as_slice() {
                    let idle = matches!(state, PeerState::Idle | PeerState::Failed { .. });
                    if idle && self.ready(cx) {
                        self.press(*id, cx);
                    }
                }
            }
            (true, "v") => {
                let held = cx.read_from_clipboard();
                let files = held.and_then(|held| {
                    held.entries().iter().find_map(|e| match e {
                        gpui::ClipboardEntry::ExternalPaths(p) => Some(p.paths().to_vec()),
                        _ => None,
                    })
                });
                let Some(files) = files else { return };
                self.take(&files, window, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn act(&self, act: Act) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let say = self.say.clone();
        move |_, _, _| say(act.clone())
    }

    fn icon(&self, id: &'static str, what: &'static str, words: &'static str) -> Stateful<Div> {
        tap(id, words)
            .size(px(32.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .hover(|d| d.bg(theme::fill()))
            .active(|d| d.bg(theme::fill2()))
            .tooltip(tip(words))
            .child(glyph(what, 16., theme::ink2()))
    }

    fn head(&self, title: &'static str, cx: &mut Context<Self>) -> Div {
        let main = self.page == Page::Main;
        let looking = self.board.looking;
        let back = match self.page {
            Page::Address => Page::Settings,
            _ => Page::Main,
        };
        let again = self.icon("look", AGAIN, "重新搜索");
        let again = again.on_click(self.act(Act::Look));
        div()
            .flex_none()
            .h(px(48.))
            .pl(px(if main { 20. } else { 8. }))
            .pr(px(8.))
            .flex()
            .items_center()
            .gap(px(4.))
            .when(!main, |d| {
                let icon = self.icon("back", super::parts::BACK, "返回");
                d.child(icon.on_click(cx.listener(move |view, _, window, cx| {
                    view.turn(back, window, cx);
                })))
            })
            .child(
                // By this the window is moved.
                bold(13., 48.)
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag)
                    .child(title),
            )
            .when(main, |d| {
                d.child(match looking {
                    true => {
                        let around = Animation::new(Duration::from_millis(1100)).repeat();
                        div()
                            .size(px(32.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(glyph(AGAIN, 16., theme::ink2()).with_animation(
                                "looking",
                                around,
                                |g, part| {
                                    let turn = gpui::percentage(part);
                                    g.with_transformation(gpui::Transformation::rotate(turn))
                                },
                            ))
                            .into_any_element()
                    }
                    false => again.into_any_element(),
                })
                .child(self.icon("settings", SETTINGS, "设置").on_click(
                    cx.listener(|view, _, window, cx| view.turn(Page::Settings, window, cx)),
                ))
            })
            .child(
                self.icon("close", CLOSE, "关闭")
                    .on_click(cx.listener(|view, _, window, cx| view.close(window, cx))),
            )
    }

    /// A line under the title, when there is something to be said.
    fn note(&self) -> Option<Div> {
        let deaf = "没有打开网络端口，现在不能收发。请关掉窗口再打开一次。";
        let words: SharedString = match (&self.board.note, self.own_note) {
            _ if self.board.deaf => deaf.into(),
            (Some(note), _) => note.clone().into(),
            (None, Some(own)) => own.into(),
            _ if self.board.reading => "正在读取文件夹……".into(),
            _ => return None,
        };
        Some(
            small(12., 17.)
                .flex_none()
                .mx(px(SIDE))
                .mb(px(6.))
                .px(px(12.))
                .py(px(7.))
                .rounded(px(9.))
                .bg(theme::fill())
                .text_color(theme::ink())
                .child(words),
        )
    }

    fn picture(&mut self, pick: &Pick, side: f32, round: f32, window: &Window) -> Div {
        let points = (side * window.scale_factor()).ceil() as u32;
        let picture = self.pictures.get((pick.id, points), &pick.path);
        // A picture fills its place; the sign of a kind of file lies in it.
        let inner = side
            * if side <= 40. {
                0.9
            } else if pick.files.is_some() {
                0.7
            } else {
                0.52
            };
        let base = div()
            .flex_none()
            .size(px(side))
            .rounded(px(round))
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden();
        match picture {
            // A folder's shows what is in it, and is not as wide as high.
            Some(p) if p.own && pick.files.is_none() => base.child(
                img(p.image)
                    .size(px(side))
                    .rounded(px(round))
                    .object_fit(ObjectFit::Cover),
            ),
            Some(p) => base
                .when(side > 40., |d| d.bg(theme::card()))
                .child(img(p.image).size(px(inner)).object_fit(ObjectFit::Contain)),
            None => base.bg(theme::card()),
        }
    }

    fn remove(&self, pick: &Pick) -> Stateful<Div> {
        tap(("remove", pick.id), format!("移除{}", pick.name))
            .size(px(24.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .opacity(0.)
            .group_hover("pick", |d| d.opacity(1.))
            .focus(|d| d.opacity(1.))
            .on_click(self.act(Act::Remove(pick.id)))
    }

    fn tile(&mut self, pick: &Pick, side: f32, window: &Window) -> Stateful<Div> {
        // The name's size and line, what is above it, and the size's.
        let (round, name, line, above, other) = match side {
            s if s >= 200. => (16., 14., 20., 12., 12.),
            s if s >= 160. => (14., 13., 18., 9., 12.),
            _ => (12., 12., 16., 7., 11.),
        };
        let remove = self.remove(pick);
        let remove = remove
            .absolute()
            .top(px(6.))
            .right(px(6.))
            .bg(rgba(0x1d1d1fb3))
            .child(glyph(CLOSE, 13., gpui::white()));
        div()
            .id(("pick", pick.id))
            .group("pick")
            .relative()
            .flex_none()
            .w(px(side))
            .child(raised(div()).rounded(px(round)).child(self.picture(
                pick,
                side - 2.,
                round - 1.,
                window,
            )))
            .child(
                div()
                    .mt(px(above))
                    .text_size(px(name))
                    .line_height(px(line))
                    .text_center()
                    .truncate()
                    .when(side >= 160., |d| d.font_weight(FontWeight::SEMIBOLD))
                    .child(pick.name.clone()),
            )
            .child(
                small(other, 16.)
                    .text_center()
                    .truncate()
                    .child(about(pick)),
            )
            .child(remove)
            .tooltip(tip(pick.name.clone()))
    }

    fn line(&mut self, at: usize, window: &Window) -> Stateful<Div> {
        let pick = self.picks[at].clone();
        let remove = self.remove(&pick).child(glyph(CLOSE, 13., theme::ink2()));
        let remove = remove.hover(|d| d.bg(theme::fill2()));
        div()
            .id(("pick", pick.id))
            .group("pick")
            .w_full()
            .h(px(44.))
            .pl(px(12.))
            .pr(px(10.))
            .flex()
            .items_center()
            .gap(px(10.))
            .child(self.picture(&pick, SMALL, 6., window))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .when(at > 0, |d| d.border_t_1().border_color(theme::line()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(13.))
                            .truncate()
                            .child(pick.name.clone()),
                    )
                    .child(small(12., 16.).flex_none().child(about(&pick)))
                    .child(remove),
            )
    }

    fn files(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let picks = self.picks.clone();
        let count: usize = picks.iter().map(|p| p.files.unwrap_or(1)).sum();
        let sum = picks.iter().fold(0u64, |s, p| s.saturating_add(p.size));
        let head = div()
            .flex_none()
            .h(px(36.))
            .pl(px(4.))
            .flex()
            .items_center()
            .child(bold(15., 20.).child(format!("{count} 个文件")))
            .child(small(13., 20.).flex_1().child(format!(" · {}", size(sum))))
            .child(
                link("more", "添加文件")
                    .on_click(cx.listener(|view, _, _, cx| view.choose(false, cx))),
            )
            .child(
                link("more-folder", "文件夹")
                    .on_click(cx.listener(|view, _, _, cx| view.choose(true, cx))),
            )
            .child(link("clear", "清空").on_click(self.act(Act::Clear)));
        let few = |side: f32, gap: f32| (side, gap, true);
        let (side, gap, middle) = match picks.len() {
            1 => few(200., 0.),
            2 => few(164., 20.),
            3 => few(124., 14.),
            _ => (124., 14., false),
        };
        let body = if picks.len() <= TILES {
            let tiles: Vec<_> = picks
                .iter()
                .map(|pick| self.tile(pick, side, window))
                .collect();
            let held = picks.first().map(|p| {
                let points = ((side - 2.) * window.scale_factor()).ceil() as u32;
                self.pictures.get((p.id, points), &p.path)
            });
            let held = held.flatten();
            div()
                .id("files")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_wrap()
                .justify_center()
                .gap(px(gap))
                .map(|d| match middle {
                    true => d.content_center().items_start().pb(px(20.)),
                    false => d
                        .content_start()
                        .justify_start()
                        .px(px(4.))
                        .pt(px(6.))
                        .pb(px(12.)),
                })
                .children(tiles)
                .on_drag(Carried, move |_, at, _, cx| {
                    let picture = held.clone();
                    cx.new(|_| Ghost { picture, count, at })
                })
                .into_any_element()
        } else {
            let lines = uniform_list(
                "list",
                picks.len(),
                cx.processor(|view, range: std::ops::Range<usize>, window, _| {
                    let lines = range.map(|at| view.line(at, window));
                    lines.collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.list)
            .size_full();
            raised(div())
                .flex_1()
                .min_h_0()
                .mt(px(4.))
                .mb(px(14.))
                .rounded(px(12.))
                .overflow_hidden()
                .bg(theme::card())
                .child(lines)
                .into_any_element()
        };
        div()
            .flex_1()
            .min_h_0()
            .px(px(SIDE))
            .flex()
            .flex_col()
            .child(head)
            .child(body)
    }

    fn canvas(&mut self, cx: &mut Context<Self>) -> Div {
        let empty = self.words.read(cx).text().is_empty();
        let alone = self.board.peers.len() == 1;
        let choose = |id, label, folder| {
            button(id, label, Weight::Plain)
                .h(px(32.))
                .px(px(14.))
                .text_size(px(13.))
                .bg(theme::fill())
                .on_click(cx.listener(move |view, _, _, cx| view.choose(folder, cx)))
        };
        let bar = div()
            .flex_none()
            .mt(px(8.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(choose("files", "选择文件", false))
            .child(choose("folder", "选择文件夹", true))
            .child(div().flex_1())
            .when(!empty && alone, |d| {
                d.child(
                    small(12., 16.)
                        .text_color(theme::ink3())
                        .child("Ctrl+Enter 发送"),
                )
            })
            .when(!empty, |d| {
                d.child(
                    link("empty", "清空").on_click(cx.listener(|view, _, window, cx| {
                        view.words.update(cx, |f, cx| f.set("", cx));
                        (view.say)(Act::Words(String::new()));
                        view.home(window, cx);
                    })),
                )
            });
        div()
            .flex_1()
            .min_h_0()
            .px(px(SIDE))
            .pb(px(14.))
            .pt(px(4.))
            .child(
                raised(div())
                    .size_full()
                    .p(px(15.))
                    .rounded(px(14.))
                    .bg(theme::card())
                    .flex()
                    .flex_col()
                    .child(div().flex_1().min_h_0().child(self.words.clone()))
                    .child(bar),
            )
    }

    /// The circle of a device, and around it how far it is.
    fn ring(&self, peer: &Peer, size: f32, behind: gpui::Hsla) -> Div {
        let around = |child: AnyElement| {
            let out = 6.;
            div()
                .absolute()
                .left(px(-out))
                .top(px(-out))
                .size(px(size + 2. * out))
                .rounded_full()
                .border(px(2.8))
                .border_color(theme::fill2())
                .child(div().absolute().inset(px(-2.8)).child(child))
        };
        let still = |part, color| around(arc(part, 0., color).size_full().into_any_element());
        let ring = match &peer.state {
            PeerState::Idle => None,
            PeerState::Waiting(_) => {
                let slow = Animation::new(Duration::from_millis(1100)).repeat();
                let turning = div().size_full().with_animation("wait", slow, |d, turn| {
                    d.child(arc(0.22, turn, theme::blue()).size_full())
                });
                Some(around(turning.into_any_element()))
            }
            PeerState::Moving { part, .. } => Some(still(*part, theme::blue())),
            PeerState::Pin { .. } => Some(still(1., theme::blue())),
            PeerState::Done => Some(still(1., theme::green())),
            PeerState::Failed { short, .. } => {
                let some = short.contains("个失败");
                let color = if some { theme::amber() } else { theme::red() };
                Some(still(1., color))
            }
        };
        let busy = matches!(peer.state, PeerState::Waiting(_) | PeerState::Moving { .. });
        div()
            .relative()
            .flex_none()
            .size(px(size))
            .child(disc(peer.look, size, behind))
            .children(ring)
            .when(busy && size == DISC, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(theme::disc())
                        .opacity(0.)
                        .group_hover("peer", |d| d.opacity(1.))
                        .child(glyph(CLOSE, 20., theme::ink())),
                )
            })
    }

    /// How it goes with it: the words, their colour, and all there is to say.
    fn state(&self, peer: &Peer, wide: bool) -> (String, gpui::Hsla, Option<String>) {
        let quiet = theme::ink2();
        match &peer.state {
            PeerState::Idle => (String::new(), quiet, None),
            PeerState::Waiting(_) => ("等待接收…".into(), quiet, None),
            PeerState::Moving { at, part: p, .. } => {
                let of = match at {
                    (_, 0 | 1) => String::new(),
                    (at, all) => format!("{at}/{all} · "),
                };
                let words = match wide {
                    true if of.is_empty() => format!("正在发送 · {}", part(*p)),
                    true => format!("正在发送 {of}{}", part(*p)),
                    false => format!("{of}{}", part(*p)),
                };
                (words, quiet, None)
            }
            PeerState::Pin { .. } => ("需要 PIN".into(), quiet, None),
            PeerState::Done => ("已发送".into(), theme::green(), None),
            PeerState::Failed { short, why, .. } => {
                let words = if wide { why } else { short };
                (words.clone(), theme::red(), Some(why.clone()))
            }
        }
    }

    /// Under the name of a device that nothing happens with.
    fn kind(&self, peer: &Peer, wide: bool) -> Div {
        let open = div()
            .flex_none()
            .text_color(theme::amber())
            .font_weight(FontWeight::SEMIBOLD)
            .child("未加密");
        let model = (!peer.model.is_empty()).then(|| peer.model.clone());
        let both = wide || peer.secure;
        div()
            .flex()
            .when(!wide, |d| d.justify_center())
            .when(!peer.secure, |d| d.child(open))
            .when(!peer.secure && wide && model.is_some(), |d| {
                d.child(div().flex_none().child(" · "))
            })
            .when_some(model.filter(|_| both), |d, m| {
                d.child(div().min_w_0().truncate().child(m))
            })
    }

    fn alone(&self, peer: &Peer, ready: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let (words, color, why) = self.state(peer, true);
        let id = peer.id;
        let (label, weight, can) = match &peer.state {
            PeerState::Idle => ("发送", Weight::Strong, ready),
            PeerState::Done => ("再发一次", Weight::Plain, ready),
            PeerState::Failed { .. } => ("重试", Weight::Strong, true),
            _ => ("取消", Weight::Plain, true),
        };
        let does = button("go", label, if can { weight } else { Weight::Plain })
            .flex_none()
            .h(px(34.))
            .px(px(18.))
            .rounded(px(17.))
            .when(!can, |d| d.text_color(theme::ink3()).cursor_default())
            .on_click(cx.listener(move |view, _, _, cx| view.press(id, cx)));
        raised(div())
            .id("alone")
            .p(px(10.))
            .pl(px(14.))
            .pr(px(14.))
            .flex()
            .items_center()
            .gap(px(16.))
            .rounded(px(16.))
            .bg(theme::card())
            .child(self.ring(peer, 46., theme::fill2()).my(px(4.)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(bold(15., 20.).truncate().child(peer.name.clone()))
                    .child(match words.is_empty() {
                        true => small(12., 16.).child(self.kind(peer, true)),
                        false => small(12., 16.).text_color(color).line_clamp(2).child(words),
                    }),
            )
            .child(does)
            .when_some(why, |d, why| d.tooltip(tip(why)))
            .drag_over::<Carried>(|d, _, _, _| d.border_color(theme::blue()))
            .on_drop(cx.listener(move |view, _: &Carried, _, cx| view.dropped(id, cx)))
    }

    /// The files were carried to this device.
    fn dropped(&mut self, id: u64, cx: &mut Context<Self>) {
        let busy = self.board.peers.iter().any(|p| {
            let calm = matches!(
                p.state,
                PeerState::Idle | PeerState::Done | PeerState::Failed { .. }
            );
            p.id == id && !calm
        });
        if !busy && self.ready(cx) {
            (self.say)(Act::Send(id));
        }
    }

    fn peer(&self, peer: &Peer, ready: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let (words, color, why) = self.state(peer, false);
        let id = peer.id;
        let calm = matches!(peer.state, PeerState::Idle | PeerState::Done);
        let open = if peer.secure { "" } else { "，未加密" };
        let all = format!("{}{open}", peer.name);
        let can = !calm || ready;
        tap(("peer", id), format!("发送到{all}，{words}"))
            .group("peer")
            .flex_none()
            .w(px(PEER))
            .pt(px(8.))
            .px(px(4.))
            .rounded(px(14.))
            .flex()
            .flex_col()
            .items_center()
            .when(!can, |d| d.opacity(0.45).cursor_default())
            .child(self.ring(peer, DISC, theme::disc()))
            .child(
                bold(13., 18.)
                    .mt(px(9.))
                    .w_full()
                    .text_center()
                    .truncate()
                    .child(peer.name.clone()),
            )
            .child(match words.is_empty() {
                true => small(12., 16.).w_full().child(self.kind(peer, false)),
                false => small(12., 16.)
                    .w_full()
                    .text_center()
                    .text_color(color)
                    .truncate()
                    .child(words),
            })
            .tooltip(tip(why.unwrap_or(match peer.model.as_str() {
                "" => all,
                model => format!("{all} · {model}"),
            })))
            .drag_over::<Carried>(|d, _, _, _| d.bg(theme::fill2()))
            .on_drop(cx.listener(move |view, _: &Carried, _, cx| view.dropped(id, cx)))
            .on_click(cx.listener(move |view, _, _, cx| view.press(id, cx)))
    }

    fn devices(&mut self, cx: &mut Context<Self>) -> Div {
        let ready = self.ready(cx);
        let peers = self.board.peers.clone();
        let base = div()
            .relative()
            .flex_none()
            // Not a border: that would be drawn over the box for the PIN.
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(1.))
                    .bg(theme::line()),
            );
        let title = bold(12., 16.)
            .text_color(theme::ink2())
            .px(px(SIDE + 4.))
            .pt(px(11.))
            .pb(px(4.))
            .child("发送给");
        match peers.as_slice() {
            [] => {
                let (first, then) = match self.board.looking {
                    true => ("正在寻找附近的设备…", "请在同一网络的设备上打开 LocalSend"),
                    false => ("未找到附近设备", "请在同一网络的设备上打开 LocalSend"),
                };
                base.px(px(SIDE + 4.))
                    .py(px(16.))
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .child(bold(13., 20.).child(first))
                            .child(small(12., 18.).child(then)),
                    )
                    .child(link("by-address", "通过 IP 添加…").on_click(
                        cx.listener(|view, _, window, cx| view.turn(Page::Address, window, cx)),
                    ))
            }
            [one] => base.p(px(SIDE)).child(self.alone(one, ready, cx)),
            two @ [_, _] => {
                let two: Vec<_> = two.iter().map(|p| self.peer(p, ready, cx)).collect();
                let row = div().pb(px(14.)).flex().justify_center().gap(px(40.));
                base.child(title).child(row.children(two))
            }
            many => {
                let all: Vec<_> = many.iter().map(|p| self.peer(p, ready, cx)).collect();
                let row = div()
                    .id("row")
                    .w_full()
                    .px(px(SIDE - 4.))
                    .pb(px(14.))
                    .flex()
                    .overflow_x_scroll()
                    .track_scroll(&self.row)
                    .children(all);
                let clear = theme::window().opacity(0.);
                let shade = |angle| {
                    let (from, to) = (theme::window(), clear);
                    let (from, to) = (linear_color_stop(from, 0.), linear_color_stop(to, 1.));
                    let shade = div().absolute().top_0().bottom_0().w(px(28.));
                    shade.bg(linear_gradient(angle, from, to))
                };
                let (at, most) = (-self.row.offset().x, self.row.max_offset().x);
                // Before it is drawn for the first time nothing is known of its width.
                let wide = PEER * many.len() as f32 + 2. * (SIDE - 4.);
                let more = match most > px(0.) {
                    true => at < most - px(1.),
                    false => wide > WIDE,
                };
                base.child(title).child(
                    div()
                        .relative()
                        .child(row)
                        .when(at > px(1.), |d| d.child(shade(90.).left_0()))
                        .when(more, |d| d.child(shade(270.).right_0())),
                )
            }
        }
        .children(self.pin_box(&peers, cx))
    }

    /// Where a device's circle has its middle.
    fn middle(&self, peers: &[Peer], at: usize) -> f32 {
        match peers.len() {
            1 => SIDE + 1. + 14. + 23.,
            2 => WIDE / 2. + (PEER + 40.) * (at as f32 - 0.5),
            _ => SIDE - 4. + PEER * (at as f32 + 0.5) + f32::from(self.row.offset().x),
        }
    }

    fn pin_box(&self, peers: &[Peer], cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let asks =
            |p: &Peer| matches!(p.state, PeerState::Pin { id, .. } if Some(id) == self.pin_of);
        let at = peers.iter().position(asks)?;
        let peer = &peers[at];
        let id = self.pin_of?;
        let typed = !self.pin.read(cx).text().trim().is_empty();
        let wrong = matches!(peer.state, PeerState::Pin { wrong: true, .. }) && !typed;
        let middle = self.middle(peers, at).clamp(30., WIDE - 30.);
        let left = (middle - PIN / 2.).clamp(14., WIDE - PIN - 14.);
        let tail = canvas(
            |_, _, _| (),
            |bounds, _, window, _| {
                let mut path = PathBuilder::fill();
                path.move_to(bounds.origin);
                path.line_to(bounds.top_right());
                path.line_to(point(bounds.center().x, bounds.bottom()));
                path.close();
                if let Ok(path) = path.build() {
                    window.paint_path(path, theme::card());
                }
            },
        );
        let edge = if wrong { theme::red() } else { theme::blue() };
        let go = button(
            "give",
            "确认",
            if typed { Weight::Strong } else { Weight::Plain },
        );
        Some(
            div()
                .absolute()
                .left(px(left))
                // Its tail is just above the circle.
                .bottom(px(if peers.len() == 1 { 90. } else { 124. }))
                .w(px(PIN))
                .occlude()
                .child(
                    div()
                        .p(px(14.))
                        .rounded(px(14.))
                        .bg(theme::card())
                        .shadow(vec![shadow(0., 1., 0.35), shadow(8., 28., 0.24)])
                        .child(
                            div()
                                .text_size(px(13.))
                                .line_height(px(18.))
                                .line_clamp(2)
                                .child(format!("输入「{}」的 PIN", peer.name)),
                        )
                        .child(
                            div()
                                .mt(px(9.))
                                .h(px(34.))
                                .px(px(10.))
                                .rounded(px(8.))
                                .bg(theme::fill())
                                .border_2()
                                .border_color(edge)
                                .child(self.pin.clone()),
                        )
                        .when(wrong, |d| {
                            d.child(
                                small(12., 16.)
                                    .mt(px(6.))
                                    .text_color(theme::red())
                                    .child("PIN 不正确，请重试"),
                            )
                        })
                        .child(
                            div()
                                .mt(px(10.))
                                .flex()
                                .gap(px(8.))
                                .child(
                                    button("no-pin", "取消", Weight::Plain)
                                        .flex_1()
                                        .h(px(32.))
                                        .text_size(px(13.))
                                        .on_click(self.act(Act::Cancel(id))),
                                )
                                .child(
                                    go.flex_1()
                                        .h(px(32.))
                                        .text_size(px(13.))
                                        .when(!typed, |d| d.text_color(theme::ink3()))
                                        .on_click(cx.listener(|view, _, _, cx| view.give_pin(cx))),
                                ),
                        ),
                )
                .child(
                    tail.absolute()
                        .left(px(middle - left - 8.))
                        .bottom(px(-6.5))
                        .w(px(16.))
                        .h(px(7.)),
                ),
        )
    }

    fn settings(&mut self, cx: &mut Context<Self>) -> Stateful<Div> {
        let board = self.board.clone();
        let on = board.receive;
        let group = || {
            raised(div())
                .rounded(px(12.))
                .bg(theme::card())
                .overflow_hidden()
        };
        let line = || {
            div()
                .min_h(px(46.))
                .px(px(14.))
                .py(px(7.))
                .flex()
                .items_center()
                .gap(px(12.))
                .text_size(px(14.))
        };
        let title = |words: &'static str| {
            bold(12., 16.)
                .text_color(theme::ink2())
                .mt(px(18.))
                .mb(px(7.))
                .px(px(12.))
                .child(words)
        };
        let next = || glyph(ON, 13., theme::ink3());
        let value = |d: Div| {
            d.flex_1()
                .min_w_0()
                .text_size(px(13.))
                .text_color(theme::ink2())
        };
        let receive = tap("receive", "接收")
            .role(Role::Switch)
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .flex_none()
            .w(px(42.))
            .h(px(25.))
            .p(px(2.))
            .rounded_full()
            .flex()
            .map(|d| match on {
                true => d.justify_end().bg(theme::button()),
                false => d.bg(theme::ink3()),
            })
            .child(
                div()
                    .size(px(21.))
                    .rounded_full()
                    .bg(gpui::white())
                    .shadow(vec![shadow(1., 3., 0.25)]),
            )
            .on_click(self.act(Act::Receive(!on)));
        let about = match on {
            true => "关闭窗口后仍可接收，每次都会先询问",
            false => "当前不会接收任何文件和文字",
        };
        let name = line()
            .child(div().flex_none().child("名称"))
            .child(div().flex_1())
            .child(
                div()
                    .w(px(210.))
                    .h(px(30.))
                    .px(px(9.))
                    .rounded(px(7.))
                    .bg(theme::fill())
                    .child(self.name.clone()),
            );
        let place = tap("place", format!("保存到 {}，更改", board.folder))
            .child(
                line()
                    .child(div().flex_none().child("保存到"))
                    .child(
                        value(div())
                            .text_right()
                            .truncate()
                            .child(board.folder.clone()),
                    )
                    .child(next()),
            )
            .hover(|d| d.bg(theme::fill()))
            .on_click(cx.listener(|view, _, _, cx| view.choose_place(cx)));
        let usual = link("usual", "改回「下载」文件夹").on_click(self.act(Act::Folder(None)));
        let friends = board.trusted.iter().enumerate().map(|(at, friend)| {
            let forget = Act::Forget(friend.fingerprint.clone());
            line()
                .when(at > 0, |d| d.border_t_1().border_color(theme::line()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(friend.alias.clone()),
                )
                .child(link(("forget", at), "移除").on_click(self.act(forget)))
        });
        let none = line().child(small(13., 18.).child("暂无设备"));
        let friends: Vec<Div> = friends.collect();
        let address = tap("address", "通过 IP 添加设备")
            .child(
                line()
                    .child(div().flex_1().child("通过 IP 添加设备"))
                    .child(next()),
            )
            .hover(|d| d.bg(theme::fill()))
            .on_click(cx.listener(|view, _, window, cx| view.turn(Page::Address, window, cx)));
        div()
            .id("page")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(20.))
            .pt(px(4.))
            .pb(px(20.))
            .child(
                group()
                    .child(name)
                    .child(
                        line()
                            .border_t_1()
                            .border_color(theme::line())
                            .child(
                                div()
                                    .flex_1()
                                    .child("接收")
                                    .child(small(12., 17.).child(about)),
                            )
                            .child(receive),
                    )
                    .child(
                        div()
                            .border_t_1()
                            .border_color(theme::line())
                            .when(!on, |d| d.opacity(0.5))
                            .child(place),
                    ),
            )
            .when(!board.usual, |d| {
                d.child(div().mt(px(4.)).px(px(4.)).flex().child(usual))
            })
            .child(title("设备"))
            .child(group().child(address))
            .child(title("自动接收"))
            .child(
                group()
                    .when(!on, |d| d.opacity(0.5))
                    .map(|d| match friends.is_empty() {
                        true => d.child(none),
                        false => d.children(friends),
                    }),
            )
            .child(
                small(12., 17.)
                    .mt(px(7.))
                    .px(px(12.))
                    .child("这些设备发来的文件会直接保存，不再询问。仅支持加密连接。"),
            )
    }

    fn by_address(&mut self, cx: &mut Context<Self>) -> Div {
        let asking = self.board.meeting == Meeting::Asking;
        let typed = !self.address.read(cx).text().trim().is_empty();
        let can = typed && !asking;
        let (words, color) = match &self.board.meeting {
            Meeting::Failed(why) => (why.clone(), theme::red()),
            Meeting::Asking => ("正在连接…".into(), theme::ink2()),
            _ => (
                "在对方的 LocalSend 里能看到 IP 地址。两台设备要连着同一个网络。".into(),
                theme::ink2(),
            ),
        };
        let add = button(
            "add",
            "添加",
            if can { Weight::Strong } else { Weight::Plain },
        );
        div()
            .flex_1()
            .px(px(20.))
            .pt(px(4.))
            .child(
                raised(div())
                    .h(px(46.))
                    .pl(px(14.))
                    .pr(px(7.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .rounded(px(12.))
                    .bg(theme::card())
                    .child(div().flex_1().h(px(30.)).child(self.address.clone()))
                    .child(
                        add.h(px(32.))
                            .px(px(16.))
                            .rounded(px(8.))
                            .text_size(px(13.))
                            .when(!can, |d| d.text_color(theme::ink3()))
                            .on_click(cx.listener(|view, _, _, cx| view.meet(cx))),
                    ),
            )
            .child(
                small(12., 18.)
                    .mt(px(9.))
                    .px(px(14.))
                    .text_color(color)
                    .child(words),
            )
    }

    /// Over all of it while files from elsewhere are above the window.
    fn drop_here(&self) -> Div {
        let words = match self.picks.is_empty() {
            true => "松开以添加",
            false => "松开以添加到列表",
        };
        div()
            .absolute()
            .inset(px(8.))
            .rounded(px(12.))
            .border_2()
            .border_dashed()
            .border_color(theme::blue())
            .bg(theme::window().blend(theme::drop()).opacity(0.94))
            .flex()
            .items_center()
            .justify_center()
            .child(bold(15., 20.).text_color(theme::blue()).child(words))
            .invisible()
            .group_drag_over::<ExternalPaths>("window", |d| d.visible())
    }
}

/// GPUI takes nothing to be under the pointer after a key was pressed, until the pointer moves; and files that are carried over
/// the window do not count as that. Without this they would be let go into nothing once something was typed.
fn wake() -> impl IntoElement {
    let heard = |e: &MouseMoveEvent, phase: DispatchPhase, window: &mut Window, cx: &mut App| {
        if phase.capture() && cx.has_active_drag() && window.last_input_was_keyboard() {
            let moved = PlatformInput::MouseMove(e.clone());
            window.defer(cx, |window, cx| _ = window.dispatch_event(moved, cx));
        }
    };
    canvas(
        |_, _, _| (),
        move |_, _, window, _| window.on_mouse_event(heard),
    )
    .absolute()
}

impl Render for BoardView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = match self.page {
            Page::Main => "互传",
            Page::Settings => "设置",
            Page::Address => "通过 IP 添加设备",
        };
        let base = div()
            .id("window")
            .group("window")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            .bg(theme::window())
            .font(font())
            .text_size(px(13.))
            .text_color(theme::ink())
            .on_key_down(cx.listener(Self::key))
            .on_drop(cx.listener(|view, paths: &ExternalPaths, window, cx| {
                view.take(paths.paths(), window, cx);
            }))
            .child(self.head(title, cx))
            .children(self.note());
        match self.page {
            Page::Main => {
                let what = match self.picks.is_empty() {
                    true => self.canvas(cx),
                    false => self.files(window, cx),
                };
                base.child(what).child(self.devices(cx))
            }
            Page::Settings => base.child(self.settings(cx)),
            Page::Address => base.child(self.by_address(cx)),
        }
        .child(self.drop_here())
        .child(wake())
    }
}

impl Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let badge = div()
            .absolute()
            .right(px(-8.))
            .top(px(-8.))
            .min_w(px(22.))
            .h(px(22.))
            .px(px(6.))
            .rounded_full()
            .bg(theme::button())
            .text_color(gpui::white())
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .flex()
            .items_center()
            .justify_center()
            .child(self.count.to_string());
        let picture = self.picture.clone();
        // Under the pointer, wherever on the files it was pressed.
        div()
            .font(font())
            .pl(self.at.x - px(32.))
            .pt(self.at.y - px(32.))
            .child(
                div()
                    .relative()
                    .size(px(64.))
                    .rounded(px(12.))
                    .bg(theme::card())
                    .shadow(vec![shadow(8., 24., 0.35)])
                    .when_some(picture, |d, p| {
                        let fit = if p.own {
                            ObjectFit::Cover
                        } else {
                            ObjectFit::Contain
                        };
                        d.child(img(p.image).size(px(64.)).rounded(px(12.)).object_fit(fit))
                    })
                    .when(self.count > 1, |d| d.child(badge)),
            )
    }
}
