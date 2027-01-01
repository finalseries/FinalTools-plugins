//! The window: the devices to send to above, and what is to be sent below. A page for the settings and one for a device's
//! address take its place for as long as they are needed.

#[path = "board/panel.rs"]
pub mod panel;

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    canvas, div, img, linear_color_stop, linear_gradient, point, px, rgba, uniform_list, Animation,
    AnimationExt, AnyElement, App, ClickEvent, Context, DispatchPhase, Div, Entity, ExternalPaths,
    FocusHandle, Focusable, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ObjectFit, PathBuilder, PathPromptOptions, Pixels, PlatformInput, Point, Role,
    ScrollHandle, SharedString, Stateful, Subscription, Task, Toggled, UniformListScrollHandle,
    Window, WindowControlArea,
};

use lang::{tr, trf, Text};

use super::field::{Field, Said};
use super::parts::*;
use super::pictures::{Picture, Pictures};
use super::{theme, Queue, Say};
use crate::hub::files;
use crate::proto::size;
use crate::scene::{Act, Board, Meeting, Peer, PeerState, Pick};
use panel::{Panel, Place, TOO_LONG};

pub const WIDE: f32 = 440.;
pub const HIGH: f32 = 544.;
/// Between the edge and what is in the window.
const SIDE: f32 = 20.;
/// The first line, by which the window is moved.
const HEAD: f32 = 46.;
/// A device among others.
const PEER: f32 = 98.;
const DISC: f32 = 56.;
/// Between a few devices, and between more; when these find no room either they are a row that is moved sideways.
const APART: f32 = 28.;
const CLOSE_BY: f32 = 4.;
/// What is beside the first and the last one of that row.
const ENDS: f32 = 12.;
/// The box for a PIN.
const PIN: f32 = 232.;
/// More files than these are a list.
const TILES: usize = 6;
/// A file in a list, and its picture.
const LINE: f32 = 44.;
const SMALL: f32 = 28.;
/// Between the ends of the list and those of its bar.
const BAR: f32 = 4.;
/// How long the list's bar stays once nothing moves any more, and how long it takes to go.
const STAYS: Duration = Duration::from_millis(900);
const GOES: Duration = Duration::from_millis(250);
/// How long the row takes to the next devices.
const GLIDE: Duration = Duration::from_millis(260);
/// What the boxes say while nothing is in them.
const WORDS: Text = Text::new("拖入文件，或输入文字", "Drop files here or type text");
const ADDRESS: Text = Text::new("例如 192.168.1.20", "Such as 192.168.1.20");
const NAME: Text = Text::new("电脑的名称", "PC name");
const CODE: Text = Text::new("输入 PIN", "Enter PIN");
const BY_ADDRESS: Text = Text::new("通过 IP 添加设备", "Add Device by IP Address");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Main,
    Settings,
    Address,
}

/// The chosen files, held by the pointer.
struct Carried;

/// The search arrow starts at its usual angle each time it appears.
#[derive(IntoElement)]
struct Searching;

impl RenderOnce for Searching {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        const TURN: Duration = Duration::from_millis(1100);
        let sign = glyph(AGAIN, 16., theme::ink2());
        let now = cx.background_executor().now();
        let state = window.use_state(cx, |_, _| (now, Rc::new(Cell::new(None))));
        let (start, spin) = state.read(cx);
        if cx.reduce_motion() {
            return sign.into_any_element();
        }
        if let Some(spin) = spin.get() {
            return sign.with_timed_transformation(spin).into_any_element();
        }

        // Sample GPUI's shared clock once, offset by how far this search has turned
        // (zero unless motion was reduced). From the next frame the scene turns
        // the arrow without asking the whole board to render again.
        let part = ((now - *start).as_secs_f32() / TURN.as_secs_f32()).fract();
        let spin = spin.clone();
        sign.with_animation(
            "looking",
            Animation::new(TURN).repeat_synced(),
            move |g, phase| {
                let from = gpui::Transformation::rotate(gpui::radians(
                    (part - phase) * std::f32::consts::TAU,
                ));
                spin.set(Some(gpui::TimedTransformation::rotation(TURN, from)));
                g.with_transformation(gpui::Transformation::rotate(gpui::percentage(part)))
            },
        )
        .into_any_element()
    }
}

/// The row of devices on its way.
struct Glide {
    from: f32,
    to: f32,
    began: Instant,
}

struct Ghost {
    picture: Option<Picture>,
    count: usize,
    at: Point<Pixels>,
}

pub struct BoardView {
    pub board: Board,
    pub picks: Arc<Vec<Pick>>,
    pub page: Page,
    /// It is FinalTools' panel, and not a window of its own.
    panel: Option<Panel>,
    /// The window's size when it was last drawn.
    size: (f32, f32),
    /// How far the settings are.
    page_at: ScrollHandle,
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
    pub(super) own_note: Option<Text>,
    pictures: Pictures,
    row: ScrollHandle,
    glide: Option<Glide>,
    list: UniformListScrollHandle,
    /// Where the list was when it was last drawn, and when that changed.
    was_at: f32,
    moved: Option<Instant>,
    /// The bar is held, so far below its upper end.
    pub grip: Option<f32>,
    _fades: Task<()>,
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

/// What a press on a device among others does, and how it goes with it.
fn to(device: &str, state: &str) -> String {
    match state {
        "" => trf!(zh: ("发送到{device}，"), en: ("Send to {device}")),
        _ => trf!("发送到{device}，{state}", "Send to {device}, {state}"),
    }
}

/// `42 个项目 · 181 MB`
fn about(pick: &Pick) -> String {
    match pick.files {
        Some(files) => {
            trf!(zh: ("{files} 个项目 · {}", size(pick.size)), en: ("{} · {}", lang::count(files, "item", "items"), size(pick.size)))
        }
        None => size(pick.size),
    }
}

impl BoardView {
    pub fn new(
        board: Board,
        picks: Arc<Vec<Pick>>,
        say: Say,
        closed: Rc<Cell<u64>>,
        place: Option<Place>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> BoardView {
        let size = match place {
            Some(_) => own_window::hosted::LARGE,
            None => (WIDE, HIGH),
        };
        let panel = place.map(|place| Panel::new(place, &board, say.clone(), cx));
        let words = cx.new(|cx| Field::new(WORDS.s(), 17., Some(26.), cx));
        let address = cx.new(|cx| Field::new(ADDRESS.s(), 15., None, cx));
        let name = cx.new(|cx| Field::new(NAME.s(), 13., None, cx));
        let pin = cx.new(|cx| Field::new(CODE.s(), 15., None, cx));
        words.update(cx, |f, cx| f.set(&board.words.1, cx));
        if panel.is_none() {
            name.update(cx, |f, cx| f.set(&board.alias, cx));
        }
        let heard = vec![
            cx.subscribe_in(&words, window, |view, _, said, window, cx| {
                view.own_note = None;
                match said {
                    Said::Changed => {
                        let text = view.words.read(cx).text().to_owned();
                        (view.say)(Act::Words(text));
                    }
                    Said::Files(paths) => view.take(paths, window, cx),
                    Said::Full => view.own_note = Some(TOO_LONG),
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
            panel,
            size,
            page_at: ScrollHandle::new(),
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
            glide: None,
            list: UniformListScrollHandle::new(),
            was_at: 0.,
            moved: None,
            grip: None,
            _fades: Task::ready(()),
            _heard: heard,
            _arriving: arriving,
        }
    }

    /// The keyboard is where one types.
    pub fn begin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settle(window, cx);
        self.home(window, cx);
    }

    fn home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = match self.picks.is_empty() {
            // The keyboard is FinalTools'.
            _ if self.panel.is_some() => self.focus.clone(),
            _ if self.pin_of.is_some() => self.pin.read(cx).focus_handle(cx),
            true => self.words.read(cx).focus_handle(cx),
            false => self.focus.clone(),
        };
        window.focus(&focus, cx);
    }

    pub fn told(&mut self, board: Board, window: &mut Window, cx: &mut Context<Self>) {
        // The language may be another.
        for (field, hint) in [
            (&self.words, WORDS),
            (&self.address, ADDRESS),
            (&self.name, NAME),
            (&self.pin, CODE),
        ] {
            field.update(cx, |f, _| f.hint(hint.s()));
        }
        let old = std::mem::replace(&mut self.board, board);
        if old.words.0 != self.board.words.0 {
            let words = self.board.words.1.clone();
            self.words.update(cx, |f, cx| f.set(&words, cx));
        }
        if old.alias != self.board.alias && self.panel.is_none() {
            let alias = self.board.alias.clone();
            self.name.update(cx, |f, cx| f.set(&alias, cx));
        }
        let met = matches!(self.board.meeting, Meeting::Met(_));
        if met && old.meeting != self.board.meeting && self.page == Page::Address {
            self.address.update(cx, |f, cx| f.set("", cx));
            self.turn(Page::Main, window, cx);
        }
        self.settle(window, cx);
        self.stand(cx);
        cx.notify();
    }

    pub fn chosen(&mut self, picks: Arc<Vec<Pick>>, window: &mut Window, cx: &mut Context<Self>) {
        let was = self.picks.is_empty();
        let there: std::collections::HashSet<u64> = picks.iter().map(|p| p.id).collect();
        for image in self.pictures.keep(|id| there.contains(&id)) {
            let _ = window.drop_image(image);
        }
        self.picks = picks;
        if self.picks.len() <= self.tiles() {
            self.grip = None;
        }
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
        self.pin_of = now;
        self.pin.update(cx, |f, cx| f.set("", cx));
        if now.is_some() {
            self.page = Page::Main;
            // Its device is to be seen.
            let at = self.board.peers.iter().position(|p| asks(p) == now);
            if let Some(at) = at {
                self.show_peer(at);
            }
        }
        self.asks_anew(cx);
        self.home(window, cx);
    }

    /// The device at this place of the row is to be seen.
    fn show_peer(&mut self, at: usize) {
        if self.gap(self.board.peers.len()).is_none() {
            self.glide = None;
            self.row_to(ENDS + PEER * (at as f32 + 0.5) - self.lane() / 2.);
        }
    }

    fn turn(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if self.panel.is_none() {
            self.rename(cx);
        }
        self.page = page;
        self.asks_anew(cx);
        self.grip = None;
        match page {
            Page::Main => self.home(window, cx),
            Page::Settings => window.focus(&self.focus, cx),
            Page::Address => {
                let focus = self.address.read(cx).focus_handle(cx);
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
        if self.panel.is_some() {
            self.name.update(cx, |f, cx| f.set("", cx));
            self.spent();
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
            self.pin.update(cx, |f, cx| f.set("", cx));
            self.spent();
            (self.say)(Act::Pin(id, pin));
        }
    }

    /// The last thing that is done.
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        self.rename(cx);
        self.closed.set(self.board.raised);
        (self.say)(Act::Closed(self.board.raised));
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.panel.is_some() {
            return self.leave_panel();
        }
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
        self.ask_for(folder, true, Act::Take, cx);
    }

    fn choose_place(&mut self, cx: &mut Context<Self>) {
        self.ask_for(true, false, |mut paths| Act::Folder(paths.pop()), cx);
    }

    /// Asks for files or folders in the system's own window; what comes of it is done.
    fn ask_for(
        &mut self,
        folders: bool,
        many: bool,
        does: fn(Vec<PathBuf>) -> Act,
        cx: &mut Context<Self>,
    ) {
        if self.asks_over(folders, many, does, cx) {
            return;
        }
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: !folders,
            directories: folders,
            multiple: many,
            prompt: None,
        });
        cx.spawn(async move |view, cx| {
            if let Ok(Ok(Some(paths))) = chosen.await {
                let _ = view.update(cx, |view, _| (view.say)(does(paths)));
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
            // There is nothing yet that could be sent.
            PeerState::Idle | PeerState::Done if !self.board.reading => self.choose(false, cx),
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
                    // To cancel takes a press on the button.
                    if state.calm() && self.ready(cx) {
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
            .debug_selector(move || id.into())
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
        let back = match self.page {
            Page::Address => Page::Settings,
            _ => Page::Main,
        };
        div()
            .flex_none()
            .h(px(HEAD))
            .pl(px(if main { 20. } else { 8. }))
            .pr(px(8.))
            .flex()
            .items_center()
            .gap(px(4.))
            .when(!main, |d| {
                let icon = self.icon("back", super::parts::BACK, tr!("返回", "Back"));
                d.child(icon.on_click(cx.listener(move |view, _, window, cx| {
                    view.turn(back, window, cx);
                })))
            })
            .child(
                // By this the window is moved.
                bold(15., HEAD)
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag)
                    .child(title),
            )
            .when(main, |d| d.children(self.tools(cx)))
            .child(
                self.icon("close", CLOSE, tr!("关闭", "Close"))
                    .on_click(cx.listener(|view, _, window, cx| view.close(window, cx))),
            )
    }

    /// To look for devices once more, and the settings.
    fn tools(&self, cx: &mut Context<Self>) -> [AnyElement; 2] {
        let again = match self.board.looking {
            true => {
                let place = div().size(px(32.)).flex().items_center().justify_center();
                place.child(Searching).into_any_element()
            }
            false => self
                .icon("look", AGAIN, tr!("重新搜索", "Search Again"))
                .on_click(self.act(Act::Look))
                .into_any_element(),
        };
        let settings = self.icon("settings", SETTINGS, tr!("设置", "Settings"));
        let settings = settings
            .on_click(cx.listener(|view, _, window, cx| view.turn(Page::Settings, window, cx)));
        [again, settings.into_any_element()]
    }

    /// A line under the title, when there is something to be said.
    fn note(&self) -> Option<Div> {
        let deaf = tr!("没有打开网络端口，现在不能收发。请关掉窗口再打开一次。", "Couldn’t open the network port, so nothing can be sent or received. Close the window and open it again.");
        let words: SharedString = match (&self.board.note, self.own_note) {
            _ if self.board.deaf => deaf.into(),
            (Some(note), _) => note.clone().into(),
            (None, Some(own)) => own.s().into(),
            _ if self.board.reading => tr!("正在读取文件夹……", "Reading folders…").into(),
            _ => return None,
        };
        let panel = self.panel.is_some();
        Some(
            small(12., 17.)
                .flex_none()
                .mx(px(12.))
                .mb(px(8.))
                .px(px(12.))
                .py(px(7.))
                .rounded(px(9.))
                .when(panel, |d| d.mx_auto().max_w(px(640.)).rounded(px(15.)))
                .bg(theme::fill())
                .text_color(theme::ink())
                .child(words),
        )
    }

    /// How large a picture is asked for that fills this place: it is seldom as wide as high, and is cut to it.
    fn points((wide, high): (f32, f32), window: &Window) -> u32 {
        (wide.max(high) * window.scale_factor()).ceil() as u32
    }

    fn picture(&mut self, pick: &Pick, place: (f32, f32), round: f32, window: &Window) -> Div {
        let (wide, high) = place;
        let points = Self::points(place, window);
        let picture = self.pictures.get((pick.id, points), &pick.path);
        // A picture fills its place; the sign of a kind of file lies in it.
        let side = wide.min(high);
        let inner = side
            * if side <= 40. {
                0.9
            } else if pick.files.is_some() {
                0.7
            } else {
                0.56
            };
        // The shadow around it is not to be seen through it.
        let behind = match self.panel {
            Some(_) => theme::fill(),
            None => theme::card().blend(theme::fill()),
        };
        let base = div()
            .flex_none()
            .w(px(wide))
            .h(px(high))
            .rounded(px(round))
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden();
        match picture {
            // A folder's shows what is in it, and is not as wide as high.
            Some(p) if p.own && pick.files.is_none() => base.child(
                img(p.image)
                    .w(px(wide))
                    .h(px(high))
                    .rounded(px(round))
                    .object_fit(ObjectFit::Cover),
            ),
            Some(p) => base
                .when(side > 40., |d| d.bg(behind))
                .child(img(p.image).size(px(inner)).object_fit(ObjectFit::Contain)),
            None => base.bg(behind),
        }
    }

    fn remove(&self, pick: &Pick) -> Stateful<Div> {
        tap(("remove", pick.id), trf!("移除{}", "Remove {}", pick.name))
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

    fn tile(
        &mut self,
        pick: &Pick,
        place: (f32, f32),
        with_size: bool,
        window: &Window,
    ) -> Stateful<Div> {
        let (wide, high) = place;
        let remove = self.remove(pick);
        let remove = remove
            .absolute()
            .top(px(6.))
            .right(px(6.))
            .bg(rgba(0x1d1d1fb3))
            .child(glyph(CLOSE, 13., gpui::white()));
        let all = format!("{} · {}", pick.name, about(pick));
        div()
            .id(("pick", pick.id))
            .group("pick")
            .relative()
            .flex_none()
            .w(px(wide))
            .child(self.raised(div()).rounded(px(12.)).child(self.picture(
                pick,
                (wide - 2., high - 2.),
                11.,
                window,
            )))
            .child(
                div()
                    .mt(px(if with_size { 8. } else { 5. }))
                    .line_height(px(17.))
                    .text_center()
                    .truncate()
                    .child(pick.name.clone()),
            )
            .when(with_size, |d| {
                d.child(small(12., 16.).text_center().truncate().child(about(pick)))
            })
            .child(remove)
            .tooltip(tip(if with_size { pick.name.clone() } else { all }))
    }

    fn line(&mut self, at: usize, window: &Window) -> Stateful<Div> {
        let pick = self.picks[at].clone();
        let remove = self.remove(&pick).child(glyph(CLOSE, 13., theme::ink2()));
        let remove = remove.hover(|d| d.bg(theme::fill2()));
        div()
            .id(("pick", pick.id))
            .group("pick")
            .w_full()
            .h(px(LINE))
            .pl(px(16.))
            .flex()
            .items_center()
            .gap(px(11.))
            .child(self.picture(&pick, (SMALL, SMALL), 6., window))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .pr(px(16.))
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

    /// A card with what is to be sent: files or a text, and under it how to add to it.
    fn tray(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if self.panel.is_some() {
            return self.panel_tray(window, cx);
        }
        let files = !self.picks.is_empty();
        let typed = !files && !self.words.read(cx).text().is_empty();
        let what = match files {
            true => self.files(window, cx),
            false => div()
                .flex_1()
                .min_h_0()
                .px(px(16.))
                .pt(px(14.))
                .child(self.words.clone()),
        };
        let add = |id, sign, label: &'static str, folder| {
            tap(id, label)
                .flex_none()
                .h(px(32.))
                .px(px(13.))
                .flex()
                .items_center()
                .gap(px(7.))
                .rounded(px(9.))
                .bg(theme::fill())
                .hover(|d| d.bg(theme::fill2()))
                .active(|d| d.opacity(0.75))
                .child(glyph(sign, 15., theme::ink()))
                .child(label)
                .on_click(cx.listener(move |view, _, _, cx| view.choose(folder, cx)))
        };
        let label = if files {
            tr!("添加文件", "Add Files")
        } else {
            // All of the line under a text finds no room with more.
            tr!("选择文件", "Add Files")
        };
        let idle = |p: &Peer| p.state == PeerState::Idle;
        let hint = match self.board.peers.as_slice() {
            _ if !files && !typed => None,
            [] => None,
            [one] => {
                (typed && one.state.calm()).then_some(tr!("Ctrl+Enter 发送", "Ctrl+Enter to send"))
            }
            many => many
                .iter()
                .all(idle)
                .then_some(tr!("点上面的设备发送", "Click a device to send")),
        };
        let foot = div()
            .flex_none()
            .px(px(12.))
            .pt(px(10.))
            .pb(px(12.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(add("files", PLUS, label, false))
            .child(add("folder", FOLDER, tr!("文件夹", "Folder"), true))
            .child(div().flex_1())
            .when_some(hint, |d, hint| {
                d.child(small(12., 16.).text_color(theme::ink3()).child(hint))
            })
            .when(typed, |d| {
                d.child(
                    link("empty", tr!("清空", "Clear"))
                        .text_color(theme::ink2())
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.words.update(cx, |f, cx| f.set("", cx));
                            (view.say)(Act::Words(String::new()));
                            view.home(window, cx);
                        })),
                )
            });
        raised(div())
            .flex_1()
            .min_h_0()
            .mx(px(12.))
            .mb(px(12.))
            .rounded(px(16.))
            .bg(theme::card())
            .flex()
            .flex_col()
            .child(what)
            .child(foot)
    }

    fn files(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let picks = self.picks.clone();
        let count: usize = picks.iter().map(|p| p.files.unwrap_or(1)).sum();
        let sum = picks.iter().fold(0u64, |s, p| s.saturating_add(p.size));
        let head = div()
            .flex_none()
            .h(px(36.))
            .pt(px(10.))
            .pl(px(16.))
            .pr(px(8.))
            .flex()
            .items_center()
            .gap(px(6.))
            .child(bold(15., 20.).child(files(count)))
            .child(small(13., 20.).flex_1().child(size(sum)))
            .child(
                link("clear", tr!("清空", "Clear"))
                    .text_color(theme::ink2())
                    .on_click(self.act(Act::Clear)),
            );
        let most = self.tiles();
        // Lower while there is something to be said above.
        let less = if self.note().is_some() { 36. } else { 0. };
        let (place, gap, with_size) = match picks.len() {
            count if self.panel.is_some() => self.tile_in_panel(count),
            1 => ((204., 204. - less), 0., true),
            2 => ((164., 176. - less), 14., true),
            3 => ((120., 176. - less), 12., true),
            4 => ((160., 98. - less / 2.), 14., false),
            _ => ((112., 98. - less / 2.), 14., false),
        };
        let held = picks.first().and_then(|p| {
            let place = match picks.len() <= most {
                true => (place.0 - 2., place.1 - 2.),
                false => (SMALL, SMALL),
            };
            let points = Self::points(place, window);
            self.pictures.get((p.id, points), &p.path)
        });
        // All of them go to a device together.
        let carried = |d: Stateful<Div>| {
            d.on_drag(Carried, move |_, at, _, cx| {
                let picture = held.clone();
                cx.new(|_| Ghost { picture, count, at })
            })
        };
        let body = if picks.len() <= most {
            let tiles: Vec<_> = picks
                .iter()
                .map(|pick| self.tile(pick, place, with_size, window))
                .collect();
            carried(div().id("files"))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .child(
                    // In the middle, and from the top when there is no room for that.
                    div()
                        .my_auto()
                        .flex_none()
                        .px(px(12.))
                        .py(px(4.))
                        .flex()
                        .flex_wrap()
                        .justify_center()
                        .gap_x(px(gap))
                        .gap_y(px(8.))
                        .children(tiles),
                )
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
            let list = carried(div().id("files")).size_full().child(lines);
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .mt(px(8.))
                .child(list)
                .children(self.bar(picks.len(), window, cx))
                .into_any_element()
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(head)
            .child(body)
    }

    /// How far the list is, how far it can be, and how high the part is that is seen.
    pub fn list_at(&self, count: usize) -> (f32, f32, f32) {
        let list = self.list.0.borrow().base_handle.clone();
        let see = f32::from(list.bounds().size.height);
        let most = (LINE * count as f32 - see).max(0.);
        ((-f32::from(list.offset().y)).clamp(0., most), most, see)
    }

    /// Over the list: that there is more of it, and a slim bar that is there while it moves.
    fn bar(
        &mut self,
        count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let (at, most, see) = self.list_at(count);
        if see <= 0. {
            // Its height is known once it was drawn.
            cx.on_next_frame(window, |_, _, cx| cx.notify());
            return Vec::new();
        }
        if most <= 0. {
            self.grip = None;
            return Vec::new();
        }
        let now = cx.background_executor().now();
        if (at - self.was_at).abs() > 0.5 {
            self.was_at = at;
            self.moved = Some(now);
            self._fades = cx.spawn(async move |view, cx| {
                cx.background_executor().timer(STAYS).await;
                let _ = view.update(cx, |_, cx| cx.notify());
            });
        }
        let still = self.moved.map(|m| now.saturating_duration_since(m));
        let seen = match still {
            _ if self.grip.is_some() => 1.,
            Some(still) if still < STAYS => 1.,
            Some(still) if still < STAYS + GOES && !cx.reduce_motion() => {
                window.request_animation_frame();
                1. - (still - STAYS).as_secs_f32() / GOES.as_secs_f32()
            }
            _ => 0.,
        };
        let (long, high) = Self::thumb(most, see);
        let top = (long - high) * at / most;
        let held = self.grip.is_some();
        let thumb = div()
            .absolute()
            .top(px(top))
            .right(px(2.))
            .h(px(high))
            .w(px(if held { 7. } else { 4. }))
            .rounded_full()
            .bg(theme::ink3().opacity(if held { 0.8 } else { 0.55 }))
            .group_hover("bar", |d| d.w(px(7.)).bg(theme::ink3().opacity(0.8)));
        let bar = div()
            .id("bar")
            .group("bar")
            .absolute()
            .top(px(BAR))
            .right(px(2.))
            .w(px(11.))
            .h(px(long))
            // Not the files under it.
            .block_mouse_except_scroll()
            .opacity(seen)
            .hover(|d| d.opacity(1.))
            .child(thumb)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, e: &MouseDownEvent, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    let top_of_bar = view.list.0.borrow().base_handle.bounds().top() + px(BAR);
                    let on = f32::from(e.position.y - top_of_bar) - top;
                    // Beside the bar's own part, that comes there.
                    let on_it = (0. ..=high).contains(&on);
                    view.grip = Some(if on_it { on } else { high / 2. });
                    view.pull(e.position.y, cx);
                }),
            );
        let shade = |angle, to_top: bool| {
            let (from, to) = (theme::card(), theme::card().opacity(0.));
            let (from, to) = (linear_color_stop(from, 0.), linear_color_stop(to, 1.));
            div()
                .absolute()
                .left_0()
                .right_0()
                .h(px(30.))
                .map(|d| if to_top { d.top_0() } else { d.bottom_0() })
                .bg(linear_gradient(angle, from, to))
                .into_any_element()
        };
        let mut over = Vec::new();
        // Nothing can be hidden by a colour that is seen through.
        let hides = self.panel.is_none();
        if hides && at > 1. {
            over.push(shade(180., true));
        }
        if hides && at < most - 1. {
            over.push(shade(0., false));
        }
        over.push(bar.into_any_element());
        // Always: a quick press is over before the next frame.
        over.push(self.pulling(cx).into_any_element());
        over
    }

    /// The bar's length, and that of the part that is moved.
    fn thumb(most: f32, see: f32) -> (f32, f32) {
        let long = (see - 2. * BAR).max(1.);
        (long, (long * see / (most + see)).max(28.).min(long))
    }

    /// The bar goes where the pointer is.
    fn pull(&mut self, to: Pixels, cx: &mut Context<Self>) {
        let Some(grip) = self.grip else { return };
        let (_, most, see) = self.list_at(self.picks.len());
        let (long, high) = Self::thumb(most, see);
        let list = self.list.0.borrow().base_handle.clone();
        let top = f32::from(to - list.bounds().top()) - BAR - grip;
        let part = (top / (long - high).max(1.)).clamp(0., 1.);
        list.set_offset(point(px(0.), px(-most * part)));
        cx.notify();
    }

    /// Hears the pointer wherever it is, for while it holds the bar.
    fn pulling(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (moves, ends) = (cx.entity().downgrade(), cx.entity().downgrade());
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                    if phase.capture() {
                        let held = e.pressed_button == Some(MouseButton::Left);
                        let _ = moves.update(cx, |view, cx| match held {
                            true => view.pull(e.position.y, cx),
                            // It was let go where this window did not hear it.
                            false => view.let_go(cx),
                        });
                    }
                });
                window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                    if phase.capture() && e.button == MouseButton::Left {
                        let _ = ends.update(cx, |view, cx| view.let_go(cx));
                    }
                });
            },
        )
        .absolute()
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        if self.grip.take().is_some() {
            // From now on it fades.
            self.was_at = f32::MIN;
            cx.notify();
        }
    }

    /// The circle of a device, and around it how far it is.
    fn ring(&self, peer: &Peer) -> Div {
        let size = DISC;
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
            PeerState::Failed { some, .. } => {
                let color = if *some { theme::amber() } else { theme::red() };
                Some(still(1., color))
            }
        };
        let busy = matches!(peer.state, PeerState::Waiting(_) | PeerState::Moving { .. });
        div()
            .relative()
            .flex_none()
            .size(px(size))
            .rounded_full()
            .when(self.panel.is_none(), |d| {
                d.shadow(vec![shadow(1., 2., 0.12)])
            })
            .child(disc(peer.look, size, self.seat()))
            .children(ring)
            .when(busy, |d| {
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
    pub(super) fn state(&self, peer: &Peer, wide: bool) -> (String, gpui::Hsla, Option<String>) {
        let quiet = theme::ink2();
        match &peer.state {
            PeerState::Idle => (String::new(), quiet, None),
            PeerState::Waiting(_) => (tr!("等待接收…", "Waiting…").into(), quiet, None),
            PeerState::Moving { at, part: p, .. } => {
                let of = match at {
                    (_, 0 | 1) => String::new(),
                    (at, all) => format!("{at}/{all} · "),
                };
                let words = match wide {
                    true if of.is_empty() => trf!("正在发送 · {}", "Sending · {}", part(*p)),
                    true => trf!("正在发送 {of}{}", "Sending {of}{}", part(*p)),
                    false => format!("{of}{}", part(*p)),
                };
                (words, quiet, None)
            }
            PeerState::Pin { .. } => (tr!("需要 PIN", "PIN required").into(), quiet, None),
            PeerState::Done => (tr!("已发送", "Sent").into(), theme::green(), None),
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
            .child(tr!("未加密", "Not encrypted"));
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
        let (label, weight) = match &peer.state {
            // What is to be sent is asked for below.
            PeerState::Idle | PeerState::Done if !ready && self.panel.is_some() => {
                (tr!("发送", "Send"), Weight::Plain)
            }
            PeerState::Idle | PeerState::Done if !ready => {
                (tr!("选择文件", "Choose Files"), Weight::Plain)
            }
            PeerState::Idle => (tr!("发送", "Send"), Weight::Strong),
            PeerState::Done => (tr!("再发一次", "Send Again"), Weight::Plain),
            PeerState::Failed { .. } => (tr!("重试", "Retry"), Weight::Strong),
            _ => (tr!("取消", "Cancel"), Weight::Plain),
        };
        let panel = self.panel.is_some();
        let does = button("go", label, weight)
            .debug_selector(|| "go".into())
            .flex_none()
            .h(px(34.))
            .px(px(20.))
            .rounded(px(17.))
            .when(panel, |d| d.h(px(38.)).px(px(30.)).rounded(px(19.)))
            .when(panel && !ready && peer.state.calm(), |d| {
                d.text_color(theme::ink3())
            })
            .on_click(cx.listener(move |view, _, _, cx| view.press(id, cx)));
        div()
            .id("alone")
            .group("peer")
            .mx(px(ENDS))
            .px(px(SIDE - ENDS))
            .when(panel, |d| d.w(px(panel::ALONE)).mx_auto())
            .py(px(6.))
            .flex()
            .items_center()
            .gap(px(16.))
            .rounded(px(16.))
            .child(self.ring(peer))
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
            .drag_over::<Carried>(|d, _, _, _| d.bg(theme::fill2()))
            .on_drop(cx.listener(move |view, _: &Carried, _, cx| view.dropped(id, cx)))
    }

    /// The files were carried to this device.
    fn dropped(&mut self, id: u64, cx: &mut Context<Self>) {
        let peer = self.board.peers.iter().find(|p| p.id == id);
        // Not to cancel what is on its way.
        if peer.is_some_and(|p| p.state.calm()) {
            self.press(id, cx);
        }
    }

    fn peer(&self, peer: &Peer, cx: &mut Context<Self>) -> Stateful<Div> {
        let (words, color, why) = self.state(peer, false);
        let id = peer.id;
        let open = match peer.secure {
            true => "",
            false => tr!("，未加密", ", not encrypted"),
        };
        let all = format!("{}{open}", peer.name);
        let picked = self.panel.as_ref().is_some_and(|p| p.picked == Some(id));
        tap(("peer", id), to(&all, &words))
            .debug_selector(|| format!("peer-{id}"))
            .group("peer")
            .flex_none()
            .w(px(PEER))
            .pt(px(8.))
            .px(px(4.))
            .pb(px(4.))
            .rounded(px(14.))
            .flex()
            .flex_col()
            .items_center()
            .when(picked, |d| d.bg(theme::fill2()))
            .hover(|d| d.bg(theme::fill()))
            .active(|d| d.bg(theme::fill2()))
            .child(self.ring(peer))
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

    fn devices(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let ready = self.ready(cx);
        let peers = self.board.peers.clone();
        let panel = self.panel.is_some();
        let base = div().relative().flex_none();
        let base = base.when(!panel, |d| d.pt(px(2.)).pb(px(14.)));
        let gap = self.gap(peers.len());
        match peers.as_slice() {
            [] => {
                let (first, then) = match self.board.looking {
                    true => (
                        tr!("正在寻找附近的设备…", "Looking for nearby devices…"),
                        tr!(
                            "在对方设备上打开 LocalSend",
                            "Open LocalSend on the other device"
                        ),
                    ),
                    false => (
                        tr!("没有找到附近的设备", "No devices found nearby"),
                        tr!(
                            "对方要打开 LocalSend，并连着同一个网络",
                            "The other device needs LocalSend open and must be on the same network"
                        ),
                    ),
                };
                let sign = div()
                    .flex_none()
                    .size(px(DISC))
                    .rounded_full()
                    .bg(self.seat())
                    .when(!panel, |d| d.shadow(vec![shadow(1., 2., 0.12)]))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(glyph(NEAR, 28., theme::ink2()));
                base.child(
                    div()
                        .pl(px(SIDE))
                        .pr(px(ENDS))
                        .when(panel, |d| {
                            d.pl(px(SIDE - ENDS)).w(px(panel::ALONE)).mx_auto()
                        })
                        .py(px(6.))
                        .flex()
                        .items_center()
                        .gap(px(16.))
                        .child(sign)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(bold(15., 20.).child(first))
                                .child(small(12., 16.).child(then)),
                        )
                        .child(link("by-address", tr!("输入 IP…", "Enter IP…")).on_click(
                            cx.listener(|view, _, window, cx| view.turn(Page::Address, window, cx)),
                        )),
                )
            }
            [one] => base.child(self.alone(one, ready, cx)),
            few if gap.is_some() => {
                let few: Vec<_> = few.iter().map(|p| self.peer(p, cx)).collect();
                let gap = px(gap.unwrap_or_default());
                base.child(div().flex().justify_center().gap(gap).children(few))
            }
            many => {
                self.move_on(window, cx);
                let all: Vec<_> = many.iter().map(|p| self.peer(p, cx)).collect();
                let count = all.len();
                let row = div()
                    .id("row")
                    .w_full()
                    .px(px(ENDS))
                    .flex()
                    .overflow_x_scroll()
                    .track_scroll(&self.row)
                    .children(all);
                let (at, most) = self.row_at(count);
                let end = |on: bool, cx: &mut Context<Self>| {
                    let (from, to) = (theme::window(), theme::window().opacity(0.));
                    let (from, to) = (linear_color_stop(from, 0.35), linear_color_stop(to, 1.));
                    let (id, sign, words) = match on {
                        true => ("on", ON, tr!("后面的设备", "Next Devices")),
                        false => ("before", BACK, tr!("前面的设备", "Previous Devices")),
                    };
                    let does = tap(id, words)
                        .size(px(28.))
                        .rounded_full()
                        .bg(self.seat())
                        .border_1()
                        .border_color(theme::line())
                        .when(!panel, |d| d.shadow(vec![shadow(1., 4., 0.18)]))
                        .flex()
                        .items_center()
                        .justify_center()
                        .occlude()
                        .hover(|d| d.bg(self.seat().blend(theme::fill())))
                        .child(glyph(sign, 13., theme::ink()))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            // From where it is going, when it still is.
                            let (at, _) = view.row_at(view.board.peers.len());
                            let at = view.glide.as_ref().map_or(at, |g| g.to);
                            view.glide_to(at + 3. * PEER * if on { 1. } else { -1. }, cx);
                        }));
                    // Beside the middle of the circles.
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .w(px(58.))
                        .pt(px(8. + (DISC - 28.) / 2.))
                        .px(px(8.))
                        .flex()
                        .map(|d| match on {
                            true => d.right_0().justify_end(),
                            false => d.left_0(),
                        })
                        // There is room for it beside the row in the panel.
                        .map(|d| match (panel, on) {
                            (true, true) => d.right(px(-46.)),
                            (true, false) => d.left(px(-46.)),
                            (false, _) => {
                                d.bg(linear_gradient(if on { 270. } else { 90. }, from, to))
                            }
                        })
                        .child(does)
                };
                let before = (at > 1.).then(|| end(false, cx));
                let after = (at < most - 1.).then(|| end(true, cx));
                let side = px((self.size.0 - self.lane()) / 2.);
                let row = div().relative().mx(side).child(row);
                base.child(row.children(before).children(after))
            }
        }
    }

    /// Between so many devices; none when they are a row that is moved.
    fn gap(&self, count: usize) -> Option<f32> {
        let wide = |gap: f32| PEER * count as f32 + gap * count.saturating_sub(1) as f32;
        let fits = |gap: &f32| wide(*gap) <= self.lane();
        [APART, CLOSE_BY].into_iter().find(fits)
    }

    /// How wide the place for the devices is.
    fn lane(&self) -> f32 {
        match self.panel {
            Some(_) => self.size.0 - 2. * panel::BESIDE,
            None => self.size.0,
        }
    }

    /// More files than these are a list.
    fn tiles(&self) -> usize {
        match self.panel {
            Some(_) => panel::TILES,
            None => TILES,
        }
    }

    /// How far the row of devices is, and how far it can be.
    fn row_at(&self, count: usize) -> (f32, f32) {
        let most = (2. * ENDS + PEER * count as f32 - self.lane()).max(0.);
        ((-f32::from(self.row.offset().x)).clamp(0., most), most)
    }

    fn row_to(&self, at: f32) {
        let (_, most) = self.row_at(self.board.peers.len());
        self.row.set_offset(point(px(-at.clamp(0., most)), px(0.)));
    }

    fn glide_to(&mut self, to: f32, cx: &mut Context<Self>) {
        let (from, most) = self.row_at(self.board.peers.len());
        let to = to.clamp(0., most);
        match cx.reduce_motion() {
            true => self.row_to(to),
            false => {
                let began = cx.background_executor().now();
                self.glide = Some(Glide { from, to, began });
            }
        }
        cx.notify();
    }

    /// The row is a little further on its way, slower towards the end.
    fn move_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Glide { from, to, began }) = self.glide else {
            return;
        };
        let gone = cx
            .background_executor()
            .now()
            .saturating_duration_since(began);
        let part = (gone.as_secs_f32() / GLIDE.as_secs_f32()).min(1.);
        self.row_to(from + (to - from) * (1. - (1. - part).powi(3)));
        match part < 1. {
            true => window.request_animation_frame(),
            false => self.glide = None,
        }
    }

    /// Where a device's circle has its middle.
    fn middle(&self, count: usize, at: usize) -> f32 {
        let (wide, before) = (self.size.0, (self.size.0 - self.lane()) / 2.);
        match self.gap(count) {
            _ if count == 1 && self.panel.is_some() => {
                (wide - panel::ALONE) / 2. + SIDE - ENDS + DISC / 2.
            }
            _ if count == 1 => SIDE + DISC / 2.,
            Some(gap) => {
                let from_the_middle = at as f32 - (count - 1) as f32 / 2.;
                wide / 2. + (PEER + gap) * from_the_middle
            }
            None => before + ENDS + PEER * (at as f32 + 0.5) - self.row_at(count).0,
        }
    }

    /// Under the device that asks for it, over all else.
    fn pin_box(&self, cx: &mut Context<Self>) -> Option<Div> {
        let peers = &self.board.peers;
        let asks =
            |p: &Peer| matches!(p.state, PeerState::Pin { id, .. } if Some(id) == self.pin_of);
        let at = peers.iter().position(asks)?;
        let peer = &peers[at];
        let id = self.pin_of?;
        let typed = !self.pin.read(cx).text().trim().is_empty();
        let wrong = matches!(peer.state, PeerState::Pin { wrong: true, .. }) && !typed;
        let wide = self.size.0;
        let middle = self.middle(peers.len(), at).clamp(30., wide - 30.);
        let left = (middle - PIN / 2.).clamp(12., wide - PIN - 12.);
        // Its tail is just below the circle, or the words under it.
        let top = match (&self.panel, peers.len()) {
            (Some(_), 1) => panel::ZONE / 2. + DISC / 2. + 12.,
            (Some(_), _) => panel::ZONE / 2. + 62.,
            (None, 1) => HEAD + 76.,
            (None, _) => HEAD + 119.,
        };
        let pin = match self.panel {
            Some(_) => self.shown(&self.pin, tr!("在上面输入 PIN", "Enter the PIN above"), cx),
            None => self.pin.clone().into_any_element(),
        };
        let tail = canvas(
            |_, _, _| (),
            |bounds, _, window, _| {
                let mut path = PathBuilder::fill();
                path.move_to(bounds.bottom_left());
                path.line_to(bounds.bottom_right());
                path.line_to(point(bounds.center().x, bounds.top()));
                path.close();
                if let Ok(path) = path.build() {
                    window.paint_path(path, theme::card());
                }
            },
        );
        let edge = if wrong { theme::red() } else { theme::blue() };
        let go = button(
            "give",
            tr!("确认", "OK"),
            if typed { Weight::Strong } else { Weight::Plain },
        );
        Some(
            div()
                .absolute()
                .left(px(left))
                .top(px(top))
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
                                .child(trf!("输入「{}」的 PIN", "Enter the PIN for {}", peer.name)),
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
                                .child(pin),
                        )
                        .when(wrong, |d| {
                            d.child(
                                small(12., 16.)
                                    .mt(px(6.))
                                    .text_color(theme::red())
                                    .child(tr!("PIN 不正确，请重试", "Incorrect PIN. Try again")),
                            )
                        })
                        .child(
                            div()
                                .mt(px(10.))
                                .flex()
                                .gap(px(8.))
                                .child(
                                    button("no-pin", tr!("取消", "Cancel"), Weight::Plain)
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
                        .top(px(-6.5))
                        .w(px(16.))
                        .h(px(7.)),
                ),
        )
    }

    fn settings(&mut self, cx: &mut Context<Self>) -> Stateful<Div> {
        let board = self.board.clone();
        let on = board.receive;
        let group = || {
            self.raised(div())
                .rounded(px(12.))
                .bg(self.layer())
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
        let receive = tap("receive", tr!("接收", "Receive"))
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
            true if self.panel.is_some() => tr!("关闭面板后仍可接收；除自动接收的设备外，都会先询问", "Works even when the panel is closed. You’re asked first, except for trusted devices"),
            true => tr!("关闭窗口后仍可接收；除自动接收的设备外，都会先询问", "Works even when the window is closed. You’re asked first, except for trusted devices"),
            false => tr!("当前不会接收任何文件和文字", "Files and text aren’t received"),
        };
        let name = line().child(div().flex_none().child(tr!("名称", "Name")));
        let name = match self.panel {
            Some(_) => name.child(self.name_in_panel(cx)),
            None => name.child(div().flex_1()).child(
                div()
                    .w(px(210.))
                    .h(px(30.))
                    .px(px(9.))
                    .rounded(px(7.))
                    .bg(theme::fill())
                    .child(self.name.clone()),
            ),
        };
        let place = tap(
            "place",
            trf!("保存到 {}，更改", "Save to {}, change", board.folder),
        )
        .child(
            line()
                .child(div().flex_none().child(tr!("保存到", "Save to")))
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
        let usual = link("usual", tr!("改回「下载」文件夹", "Use Downloads Folder"))
            .on_click(self.act(Act::Folder(None)));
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
                .child(link(("forget", at), tr!("移除", "Remove")).on_click(self.act(forget)))
        });
        let none = line().child(small(13., 18.).child(tr!("暂无设备", "No devices")));
        let friends: Vec<Div> = friends.collect();
        let address = tap("address", BY_ADDRESS.s())
            .debug_selector(|| "address".into())
            .child(
                line()
                    .child(div().flex_1().child(BY_ADDRESS.s()))
                    .child(next()),
            )
            .hover(|d| d.bg(theme::fill()))
            .on_click(cx.listener(|view, _, window, cx| view.turn(Page::Address, window, cx)));
        let page = div()
            .id("page")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.page_at)
            .px(px(self.beside_page()))
            .pt(px(4.))
            .pb(px(20.));
        if board.apart {
            let at = tr!("名称、接收、保存位置和自动接收的设备，在「管理中心 › 我的扩展 › LocalSend 互传」里设置。", "Choose the name, where files are saved, trusted devices, and whether to receive in Management Center › My Extensions › LocalSend Transfer.");
            let at = small(12., 17.).mt(px(9.)).px(px(12.)).child(at);
            return page.child(group().child(address)).child(at);
        }
        page.child(
            group()
                .child(name)
                .child(
                    line()
                        .border_t_1()
                        .border_color(theme::line())
                        .child(
                            div()
                                .flex_1()
                                .child(tr!("接收", "Receive"))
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
        .child(title(tr!("设备", "Devices")))
        .child(group().child(address))
        .child(title(tr!("自动接收", "Trusted devices")))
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
                .child(tr!("这些设备发来的文件会直接保存，不再询问。仅支持加密连接。", "Files from these devices are saved without asking. Works only with encrypted connections.")),
        )
    }

    fn by_address(&mut self, cx: &mut Context<Self>) -> Div {
        let asking = self.board.meeting == Meeting::Asking;
        let typed = !self.address.read(cx).text().trim().is_empty();
        let can = typed && !asking;
        let (words, color) = match &self.board.meeting {
            Meeting::Failed(why) => (why.to_string(), theme::red()),
            Meeting::Asking => (tr!("正在连接…", "Connecting…").into(), theme::ink2()),
            _ => (
                tr!("在对方的 LocalSend 里能看到 IP 地址。两台设备要连着同一个网络。", "You can find the IP address in LocalSend on the other device. Both devices must be on the same network.").into(),
                theme::ink2(),
            ),
        };
        let add = button(
            "add",
            tr!("添加", "Add"),
            if can { Weight::Strong } else { Weight::Plain },
        );
        let address = match self.panel {
            Some(_) => self.shown(
                &self.address,
                tr!(
                    "在上面输入 IP 地址，例如 192.168.1.20",
                    "Enter the IP address above, such as 192.168.1.20"
                ),
                cx,
            ),
            None => self.address.clone().into_any_element(),
        };
        div()
            .flex_1()
            .px(px(self.beside_page()))
            .pt(px(4.))
            .child(
                self.raised(div())
                    .h(px(46.))
                    .pl(px(14.))
                    .pr(px(7.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .rounded(px(12.))
                    .bg(self.layer())
                    .child(div().flex_1().min_w_0().h(px(30.)).child(address))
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
            true => tr!("松开以添加", "Release to add"),
            false => tr!("松开以添加到列表", "Release to add to the list"),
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
        let size = window.viewport_size();
        self.size = (size.width.into(), size.height.into());
        if self.panel.is_some() {
            return self.in_panel(window, cx);
        }
        let title = match self.page {
            Page::Main => tr!("发送给", "Send To"),
            Page::Settings => tr!("设置", "Settings"),
            Page::Address => BY_ADDRESS.s(),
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
            .child(self.head(title, cx));
        match self.page {
            Page::Main => base
                .child(self.devices(window, cx))
                .children(self.note())
                .child(self.tray(window, cx))
                .children(self.pin_box(cx)),
            Page::Settings => base.children(self.note()).child(self.settings(cx)),
            Page::Address => base.children(self.note()).child(self.by_address(cx)),
        }
        .child(self.drop_here())
        .child(wake())
        .into_any_element()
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
