//! The board as FinalTools' panel: on its ground, as wide as it is, and with its box as the only one. The keyboard stays there,
//! so what is typed and pressed comes by way of FinalTools. The box is for the text to be sent, or for the name, the
//! address or the PIN that is asked for at the moment.

use ft_plugin_guest::core::ui::{Event, Kind, Node, Tree};
use ft_plugin_guest::Remote;
use gpui::ClipboardEntry;
use own_window::hosted::{Stand, LARGE};

use super::*;
use crate::app::{self, Ask};
use crate::win;
use crate::window::card::{self, Cards};
use crate::window::native;

/// The devices' part of the panel, above.
pub const ZONE: f32 = 150.;
/// What is beside their row: the arrows, and the two buttons at the right.
pub const BESIDE: f32 = 88.;
/// How wide it is around a device that is there alone.
pub const ALONE: f32 = 520.;
/// More files than these are a list.
pub const TILES: usize = 12;
/// Files in a line, and between them.
const LINE_OF: usize = 6;
const GAP: f32 = 14.;
/// What is not the devices and the files is no wider.
const PAGE: f32 = 560.;
/// Around the card with the files.
const PAD: f32 = 12.;
/// Characters of a text.
const LONGEST: usize = 50_000;
pub(super) const TOO_LONG: Text = Text::new(
    "这段文字太长了，请存成文件再发。",
    "This text is too long. Save it as a file, then send the file.",
);
const UNCLEAR: Text = Text::new(
    "输入框里还有之前填的内容，请先清空再输入。",
    "The box still has what you entered before. Clear it, then type again.",
);
const NOTHING: Text = Text::new(
    "剪贴板里没有文件或文字。",
    "There are no files or text on the clipboard.",
);
/// How far the arrows move a page, and how many files the keys for that.
const STEP: f32 = 48.;
const LINES: f32 = 6.;

/// Where the panel is.
pub struct Place {
    pub remote: Remote,
    /// What FinalTools knows the window by; none where Windows does not let it stand there.
    pub window: Option<u64>,
    /// None in a test.
    pub stand: Option<Stand>,
}

/// What FinalTools' box is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum For {
    Words,
    Pin,
    Name,
    Address,
}

/// What is in FinalTools' box, which only the person can change, and how much of it was for something else.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Typed {
    all: String,
    spent: String,
    /// Among that is what is not a text to be sent, as a PIN.
    apart: bool,
    /// That was changed, so that nobody can tell what is what until it is all gone.
    unclear: bool,
}

impl Typed {
    /// The box has this now: what of it is for what is asked now. None if nobody can tell since what was for something else
    /// was changed: then nothing that is there counts, nor what comes to it.
    fn now(&mut self, text: &str) -> Option<String> {
        self.all = text.into();
        // With both flags clear, disjoint texts already give the same result below:
        // neither can be a prefix of the other unless one is empty.
        if (self.apart || self.unclear) && !text.contains(|c| self.spent.contains(c)) {
            (self.spent, self.apart, self.unclear) = Default::default();
            return Some(text.into());
        }
        if !self.unclear {
            if self.spent.starts_with(text) {
                // It is being cleared.
                self.spent = text.into();
            }
            if let Some(new) = text.strip_prefix(self.spent.as_str()) {
                return Some(new.into());
            }
            if !self.apart {
                self.spent = String::new();
                return Some(text.into());
            }
        }
        (self.spent, self.unclear) = (text.into(), true);
        None
    }

    /// Something else is asked for from here on. `apart` if one of the two is no text to be sent.
    fn turn(&mut self, apart: bool) {
        self.spent = self.all.clone();
        self.apart = !self.spent.is_empty() && (self.apart || apart);
    }
}

pub(super) struct Panel {
    place: Place,
    /// It is to be seen: FinalTools opened it and did not close it since.
    open: bool,
    /// Whether FinalTools was told that there is something to go back from.
    told: Option<bool>,
    asks: For,
    typed: Typed,
    /// The box as it was when something else than the text was asked for.
    away: Option<Typed>,
    /// The text to be sent that is before what is typed, and whether it was pasted: it may have lines, as the box has not.
    before: String,
    pasted: bool,
    /// The device chosen with the keys.
    pub picked: Option<u64>,
    /// The system's window for files is open.
    asking: Option<Arc<win::Choice>>,
    /// How often it was opened again: what was asked for before is not for this time.
    times: u64,
    cards: Entity<Cards>,
}

impl Panel {
    pub fn new(place: Place, board: &Board, say: Say, cx: &mut Context<BoardView>) -> Panel {
        let cards = board.cards.clone();
        Panel {
            place,
            open: true,
            told: None,
            asks: For::Words,
            typed: Typed::default(),
            away: None,
            before: String::new(),
            pasted: false,
            picked: None,
            asking: None,
            times: 0,
            cards: cx.new(|_| Cards::new(cards, say, true)),
        }
    }
}

impl BoardView {
    /// Whether Windows let the window be one for the panel.
    pub fn stands(&self) -> bool {
        self.panel
            .as_ref()
            .is_some_and(|p| p.place.window.is_some())
    }

    /// FinalTools opened the panel again.
    pub fn again_open(
        &mut self,
        remote: Remote,
        board: Board,
        picks: Arc<Vec<Pick>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = &mut self.panel else { return };
        panel.place.remote = remote;
        panel.times += 1;
        (panel.open, panel.told, panel.asks) = (true, None, For::Words);
        (panel.typed, panel.away, panel.picked) = Default::default();
        (panel.before, panel.pasted) = Default::default();
        (self.page, self.pin_of, self.own_note, self.glide) = (Page::Main, None, None, None);
        for field in [&self.words, &self.address, &self.name, &self.pin] {
            field.update(cx, |f, cx| f.set("", cx));
        }
        self.chosen(picks, window, cx);
        self.told(board, window, cx);
    }

    /// FinalTools closed it. What goes on does so in the hub.
    pub fn closed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.grip = None;
        if let Some(panel) = &mut self.panel {
            panel.open = false;
            if let (Some(own), Some(choice)) = (native(window), &panel.asking) {
                win::choose_no_more(own, choice.clone());
            }
        }
        cx.notify();
    }

    /// The panel closes, and nothing else.
    pub(super) fn leave_panel(&self) {
        if let Some(panel) = &self.panel {
            panel.place.remote.close();
            // FinalTools does not say so of what the plug-in closed.
            let raised = self.board.raised;
            app::ask(Ask::Leave(Some(raised)));
            (self.say)(Act::Closed(raised));
        }
    }

    /// Tells FinalTools that this window is the panel, and whether Esc is for it: while there is something to go back
    /// from. The cards are the hub's.
    pub(super) fn stand(&mut self, cx: &mut Context<Self>) {
        let back = self.page != Page::Main || self.pin_of.is_some();
        let Some(panel) = self.panel.as_mut().filter(|p| p.open) else {
            return;
        };
        let all = &self.board.cards;
        panel
            .cards
            .update(cx, |cards, cx| cards.told(all.clone(), cx));
        let Some(window) = panel.place.window else {
            return;
        };
        if panel.told.replace(back) != Some(back) {
            let kind = Kind::Window {
                window,
                height: LARGE.1 as u32,
                back,
                keys: false,
                action: None,
            };
            let id = "window".into();
            panel.place.remote.ui(Tree {
                root: Node { id, kind },
            });
        }
    }

    /// What was typed so far was for what is done now.
    pub(super) fn spent(&mut self) {
        if let Some(panel) = &mut self.panel {
            panel.typed.turn(true);
        }
    }

    /// The page is another, or a device wants a PIN: what was typed is not for that.
    pub(super) fn asks_anew(&mut self, cx: &mut Context<Self>) {
        let now = match self.page {
            Page::Main if self.pin_of.is_some() => For::Pin,
            Page::Main => For::Words,
            Page::Settings => For::Name,
            Page::Address => For::Address,
        };
        let Some(panel) = &mut self.panel else { return };
        if panel.asks == now {
            // Of another transfer, maybe.
            if now == For::Pin {
                panel.typed.turn(true);
            }
            return;
        }
        if panel.asks == For::Words {
            panel.away = Some(panel.typed.clone());
        }
        panel.asks = now;
        panel.typed.turn(true);
        if now == For::Words {
            match panel.away.take() {
                // As if nothing had been between.
                Some(away) if away.all == panel.typed.all => panel.typed = away,
                _ => panel.before = self.words.read(cx).text().into(),
            }
        }
        for field in [&self.name, &self.address] {
            field.update(cx, |f, cx| f.set("", cx));
        }
    }

    /// This is in FinalTools' box now.
    pub fn typed(&mut self, text: &str, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.panel else { return };
        let new = panel.typed.now(text);
        self.own_note = new.is_none().then_some(UNCLEAR);
        let new = new.unwrap_or_default();
        let field = match panel.asks {
            For::Pin => &self.pin,
            For::Name => &self.name,
            For::Address => &self.address,
            For::Words => {
                if text.is_empty() && !panel.pasted {
                    panel.before.clear();
                }
                let all = panel.before.clone() + &new;
                self.write(&all, cx);
                return;
            }
        };
        field.update(cx, |f, cx| f.set(&new, cx));
        cx.notify();
    }

    /// This is the text to be sent now, unless it is too long: then it stays as it was, and that is told.
    fn write(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        cx.notify();
        if text.chars().count() > LONGEST {
            self.own_note = Some(TOO_LONG);
            return false;
        }
        if text != self.words.read(cx).text() {
            self.words.update(cx, |f, cx| f.set(text, cx));
            (self.say)(Act::Words(text.into()));
        }
        true
    }

    fn empty(&mut self, cx: &mut Context<Self>) {
        if let Some(panel) = &mut self.panel {
            (panel.before, panel.pasted) = Default::default();
            panel.typed.turn(false);
        }
        self.write("", cx);
    }

    /// Files from the clipboard, or a text with its lines, which FinalTools' box has none of.
    fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let held = cx.read_from_clipboard();
        let files = held.as_ref().and_then(|held| {
            held.entries().iter().find_map(|e| match e {
                ClipboardEntry::ExternalPaths(p) => Some(p.paths().to_vec()),
                _ => None,
            })
        });
        self.own_note = None;
        if let Some(files) = files.filter(|f| !f.is_empty()) {
            return self.take(&files, window, cx);
        }
        let text = held.and_then(|held| held.text()).unwrap_or_default();
        if text.trim_start().is_empty() {
            self.own_note = Some(NOTHING);
        } else if text.len() > 4 * LONGEST {
            // Each character after replacing CRLF accounts for at most four input bytes.
            cx.notify();
            self.own_note = Some(TOO_LONG);
        } else {
            let text = text.replace("\r\n", "\n");
            let all = self.words.read(cx).text().to_owned() + &text;
            if self.write(&all, cx) {
                if let Some(panel) = &mut self.panel {
                    (panel.before, panel.pasted) = (all, true);
                    // It is before the pasted one, and cannot be changed there any more.
                    panel.typed.turn(true);
                }
            }
        }
        cx.notify();
    }

    /// A key FinalTools' box had no use for.
    pub fn pressed(&mut self, event: &Event, window: &mut Window, cx: &mut Context<Self>) {
        let Event::Key {
            key,
            ctrl,
            alt,
            shift,
            win,
            held,
        } = event
        else {
            return;
        };
        let pin = self.pin_of.is_some();
        match (*ctrl, *alt, key.as_str()) {
            _ if *win => return,
            (false, true, "v") if self.page == Page::Main && !pin => self.paste(window, cx),
            (_, true, _) => return,
            (true, _, "w") => return self.leave_panel(),
            (true, _, "o") if self.page == Page::Main => self.choose(*shift, cx),
            (true, _, "r") => (self.say)(Act::Look),
            (_, _, "enter") if !held => self.enter(cx),
            (true, ..) => return,
            (_, _, "escape") => self.back(window, cx),
            // To cancel takes more than one letter too many taken back.
            (_, _, "backspace") if !pin => self.back(window, cx),
            (_, _, key) => match (self.page, key) {
                (Page::Settings, "up") => Self::scroll(&self.page_at, -STEP),
                (Page::Settings, "down") => Self::scroll(&self.page_at, STEP),
                (Page::Main, "pageup" | "pagedown") => {
                    let by = LINE * LINES * if key == "pageup" { -1. } else { 1. };
                    Self::scroll(&self.list.0.borrow().base_handle, by);
                }
                (Page::Main, "tab") if !pin => self.pick(!*shift),
                (Page::Main, "up" | "left") if !pin => self.pick(false),
                (Page::Main, "down" | "right") if !pin => self.pick(true),
                _ => return,
            },
        }
        self.stand(cx);
        cx.notify();
    }

    fn scroll(what: &ScrollHandle, by: f32) {
        let most = what.max_offset().y;
        let to = (what.offset().y - px(by)).clamp(-most, px(0.));
        what.set_offset(point(what.offset().x, to));
    }

    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match (self.pin_of, self.page) {
            (Some(id), Page::Main) => (self.say)(Act::Cancel(id)),
            (_, Page::Main) => {}
            (_, Page::Address) => self.turn(Page::Settings, window, cx),
            (_, Page::Settings) => self.turn(Page::Main, window, cx),
        }
    }

    /// Another device is the one that Enter sends to.
    fn pick(&mut self, on: bool) {
        let peers = &self.board.peers;
        let Some(panel) = self.panel.as_mut().filter(|_| !peers.is_empty()) else {
            return;
        };
        let was = peers.iter().position(|p| Some(p.id) == panel.picked);
        let count = peers.len();
        let at = match (was, on) {
            (None, true) => 0,
            (None, false) => count - 1,
            (Some(at), true) => (at + 1) % count,
            (Some(at), false) => (at + count - 1) % count,
        };
        panel.picked = Some(peers[at].id);
        self.show_peer(at);
    }

    /// The device Enter sends to: the one that was chosen, or the only one there is. Which one is not guessed, nor is another
    /// one taken for a chosen one that is away.
    fn aimed(&self) -> Option<&Peer> {
        match (self.panel.as_ref()?.picked, self.board.peers.as_slice()) {
            (Some(picked), all) => all.iter().find(|p| p.id == picked),
            (None, [one]) => Some(one),
            _ => None,
        }
    }

    fn enter(&mut self, cx: &mut Context<Self>) {
        match self.panel.as_ref().map(|p| p.asks) {
            Some(For::Pin) => self.give_pin(cx),
            Some(For::Address) => self.meet(cx),
            // It has no name to change where FinalTools has the settings.
            Some(For::Name) if self.board.apart => {}
            Some(For::Name) if !self.name.read(cx).text().trim().is_empty() => self.rename(cx),
            Some(For::Words) if self.ready(cx) => {
                // To cancel takes a press on the button.
                if let Some(id) = self.aimed().filter(|p| p.state.calm()).map(|p| p.id) {
                    self.press(id, cx);
                }
            }
            _ => {}
        }
    }

    /// Asks for files over the panel. False where there is none.
    pub(super) fn asks_over(
        &mut self,
        folders: bool,
        many: bool,
        does: fn(Vec<PathBuf>) -> Act,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(panel) = &mut self.panel else {
            return false;
        };
        let (Some(_), Some(own)) = (&panel.place.stand, panel.place.window) else {
            return false;
        };
        // By a key it may be asked for while it is there.
        if panel.asking.is_some() {
            return true;
        }
        let (choice, times) = (Arc::new(win::Choice::default()), panel.times);
        panel.asking = Some(choice.clone());
        let came = Queue::new();
        let to = came.clone();
        std::thread::spawn(move || {
            to.put(Some(win::choose(own as isize, folders, many, &choice)));
        });
        cx.spawn(async move |view, cx| {
            let paths = came.next().await.flatten();
            let _ = view.update(cx, |view, _| {
                let Some(panel) = &mut view.panel else { return };
                panel.asking = None;
                if !panel.open || panel.times != times {
                    return;
                }
                // The keyboard is where it was.
                panel.place.remote.front();
                if let Some(paths) = paths {
                    (view.say)(does(paths));
                }
            });
        })
        .detach();
        true
    }

    /// What the cards are made of.
    pub(super) fn layer(&self) -> gpui::Hsla {
        match self.panel {
            Some(_) => theme::glass(),
            None => theme::card(),
        }
    }

    /// Behind a device.
    pub(super) fn seat(&self) -> gpui::Hsla {
        match self.panel {
            Some(_) => theme::fill2(),
            None => theme::disc(),
        }
    }

    /// A shadow would be seen through what lies on the glass.
    pub(super) fn raised(&self, d: Div) -> Div {
        match self.panel {
            Some(_) => d.border_1().border_color(theme::line().opacity(0.6)),
            None => super::raised(d),
        }
    }

    /// Between a page and the edge.
    pub(super) fn beside_page(&self) -> f32 {
        match self.panel {
            Some(_) => ((self.size.0 - PAGE) / 2.).max(SIDE),
            None => SIDE,
        }
    }

    /// What is typed in FinalTools' box for this, or where to type it.
    pub(super) fn shown(&self, field: &Entity<Field>, hint: &'static str, cx: &App) -> AnyElement {
        let text = field.read(cx).text().to_owned();
        let line = div().size_full().flex().items_center().text_size(px(14.));
        let words = div().min_w_0().truncate();
        match text.is_empty() {
            true => line.text_color(theme::ink3()).child(words.child(hint)),
            false => line.child(words.child(text)),
        }
        .into_any_element()
    }

    pub(super) fn name_in_panel(&self, cx: &App) -> Div {
        let typed = self.name.read(cx).text().to_owned();
        let (name, color, about) = match typed.trim().is_empty() {
            true => (
                self.board.alias.clone(),
                theme::ink2(),
                tr!(
                    "在上面输入新名称可以更改",
                    "Type a new name above to change it"
                ),
            ),
            false => (
                typed,
                theme::ink(),
                tr!("按 Enter 保存", "Press Enter to save"),
            ),
        };
        div()
            .flex_1()
            .min_w_0()
            .text_right()
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(color)
                    .truncate()
                    .child(name),
            )
            .child(small(12., 17.).child(about))
    }

    /// How large a file is among so many, what is between them, and whether its size is under its name.
    pub(super) fn tile_in_panel(&self, count: usize) -> ((f32, f32), f32, bool) {
        let less = if self.note().is_some() { 40. } else { 0. };
        // Without the line above the files and the one with the buttons.
        let room = self.size.1 - ZONE - PAD - less - 96.;
        let wide = self.size.0 - 2. * PAD - 2. * PAD - 2.;
        let each = |many: usize| (wide - GAP * (many - 1) as f32) / many as f32;
        match count {
            0..=4 => {
                let (most, high) = [(280f32, 232f32), (250., 212.), (220., 190.), (200., 172.)]
                    [count.saturating_sub(1)];
                let place = (each(count.max(1)).min(most), high.min(room - 52.).max(60.));
                (place, GAP, true)
            }
            5..=LINE_OF => {
                let high = 126f32.min(room - 52.).max(60.);
                ((each(LINE_OF).min(144.), high), GAP, true)
            }
            _ => {
                let high = 116f32.min((room - 16.) / 2. - 24.).max(56.);
                ((each(LINE_OF).min(144.), high), GAP, false)
            }
        }
    }

    /// A button beside others to add something.
    fn add(
        &self,
        id: &'static str,
        sign: &'static str,
        label: &'static str,
        keys: &'static str,
    ) -> Stateful<Div> {
        tap(id, label)
            .debug_selector(move || id.into())
            .flex_none()
            .h(px(30.))
            .px(px(14.))
            .flex()
            .items_center()
            .gap(px(7.))
            .rounded(px(15.))
            .bg(theme::fill())
            .hover(|d| d.bg(theme::fill2()))
            .active(|d| d.opacity(0.75))
            .tooltip(tip(keys))
            .child(glyph(sign, 14., theme::ink()))
            .child(label)
    }

    /// What is to be sent: files or a text, and under it how to add to it.
    pub(super) fn panel_tray(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let files = !self.picks.is_empty();
        let typed = !self.words.read(cx).text().is_empty();
        let label = if files {
            tr!("添加文件", "Add Files")
        } else {
            tr!("选择文件", "Choose Files")
        };
        let adds = [
            self.add("files", PLUS, label, "Ctrl+O")
                .on_click(cx.listener(|view, _, _, cx| view.choose(false, cx))),
            self.add("folder", FOLDER, tr!("文件夹", "Folder"), "Ctrl+Shift+O")
                .on_click(cx.listener(|view, _, _, cx| view.choose(true, cx))),
            self.add("paste", PASTE, tr!("粘贴", "Paste"), "Alt+V")
                .on_click(cx.listener(|view, _, window, cx| view.paste(window, cx))),
        ];
        let card = self
            .raised(div())
            .flex_1()
            .min_h_0()
            .mx(px(PAD))
            .mb(px(PAD))
            .rounded(px(12.))
            .bg(self.layer())
            .flex()
            .flex_col();
        if !files && !typed {
            let begin = div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .child(glyph(DROP, 52., theme::ink3()))
                .child(
                    bold(17., 24.)
                        .mt(px(14.))
                        .child(tr!("把文件拖到这里", "Drop files here")),
                )
                .child(small(13., 20.).mt(px(2.)).child(tr!(
                    "要发文字，直接在上面输入",
                    "To send text, type it above"
                )))
                .child(div().mt(px(20.)).flex().gap(px(8.)).children(adds));
            return card.child(begin);
        }
        let what = match files {
            true => self.files(window, cx),
            false => {
                let text = self.words.read(cx).text().to_owned();
                let words = div()
                    .id("words")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(20.))
                    .pt(px(18.))
                    .text_size(px(17.))
                    .line_height(px(26.));
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(words.child(text))
            }
        };
        let hint = match self.aimed() {
            _ if files && typed => Some(tr!(
                "现在发的是文件；清空文件后发文字",
                "Only the files are sent. Clear them to send the text"
            )),
            Some(peer) => peer
                .state
                .calm()
                .then_some(tr!("Enter 发送", "Press Enter to send")),
            None if self.board.peers.is_empty() => None,
            None => Some(tr!(
                "点上面的设备发送，或用 ↑ ↓ 选择",
                "Click a device above to send, or choose one with ↑ and ↓"
            )),
        };
        let foot = div()
            .flex_none()
            .px(px(12.))
            .pt(px(8.))
            .pb(px(12.))
            .flex()
            .items_center()
            .gap(px(8.))
            .children(adds)
            .child(div().flex_1())
            .when_some(hint, |d, hint| d.child(small(12., 16.).child(hint)))
            .when(!files, |d| {
                d.child(
                    link("empty", tr!("清空", "Clear"))
                        .debug_selector(|| "empty".into())
                        .text_color(theme::ink2())
                        .on_click(cx.listener(|view, _, _, cx| view.empty(cx))),
                )
            });
        card.child(what).child(foot)
    }

    /// The line above a page: back, and what it is.
    fn page_head(&self, title: &'static str, cx: &mut Context<Self>) -> Div {
        div()
            .flex_none()
            .h(px(52.))
            .px(px((self.beside_page() - 40.).max(8.)))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                self.icon("back", super::BACK, tr!("返回", "Back"))
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.back(window, cx);
                        view.stand(cx);
                    })),
            )
            .child(bold(17., 24.).child(title))
    }

    pub(super) fn in_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.stand(cx);
        let Some(panel) = &self.panel else {
            return div().into_any_element();
        };
        if !panel.open {
            // Nothing that turns goes on turning where nobody sees it.
            return div().into_any_element();
        }
        let (remote, cards) = (panel.place.remote.clone(), panel.cards.clone());
        let stand = panel.place.stand.clone();
        let has_cards = !self.board.cards.is_empty();
        let base = div()
            .id("window")
            .group("window")
            .relative()
            .size_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            .font_family("Microsoft YaHei UI")
            .text_size(px(13.))
            .text_color(theme::ink())
            .cursor_default()
            // The keyboard may be with another program, and this window cannot take it.
            .capture_any_mouse_down(move |_: &MouseDownEvent, _, _| remote.front())
            .on_drop(cx.listener(|view, paths: &ExternalPaths, window, cx| {
                view.take(paths.paths(), window, cx);
            }));
        let base = match self.page {
            Page::Main => {
                let zone = div()
                    .relative()
                    .flex_none()
                    .h(px(ZONE))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .child(self.devices(window, cx))
                    .child(
                        div()
                            .absolute()
                            .top(px(10.))
                            .right(px(PAD))
                            .flex()
                            .children(self.tools(cx)),
                    );
                base.child(zone)
                    .children(self.note())
                    .child(self.tray(window, cx))
                    .children(self.pin_box(cx))
            }
            Page::Settings => base
                .child(self.page_head(tr!("设置", "Settings"), cx))
                .children(self.note())
                .child(self.settings(cx)),
            Page::Address => base
                .child(self.page_head(BY_ADDRESS.s(), cx))
                .children(self.note())
                .child(self.by_address(cx)),
        };
        let corner = || div().absolute().right_0().bottom_0().w(px(card::WIDE));
        let base = base
            .when(has_cards, |d| d.child(corner().child(cards)))
            .child(self.drop_here())
            .child(wake());
        match stand {
            Some(stand) => stand.comes(base).into_any_element(),
            None => base.into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clearing_text_only_keeps_a_prefix_of_the_old_text() {
        let samples = ["", "a", "ab", "ba", "你", "你好", "好a", "🦀", "e\u{301}"];
        for old in samples {
            for new in samples {
                let mut typed = Typed::default();
                typed.now(old);
                typed.turn(false);
                // Compare with first ruling out any shared character, as for a change of field.
                let spent = if !new.contains(|c| old.contains(c)) {
                    ""
                } else if old.starts_with(new) {
                    new
                } else if new.starts_with(old) {
                    old
                } else {
                    ""
                };
                assert_eq!(typed.now(new).as_deref(), Some(&new[spent.len()..]));
                assert_eq!(typed.spent, spent);
                assert_eq!(typed.all, new);
                assert!(!typed.apart && !typed.unclear);
            }
        }
    }

    #[test]
    fn what_was_typed_for_one_thing_is_not_for_the_next() {
        let mut typed = Typed::default();
        assert_eq!(typed.now("你好").as_deref(), Some("你好"));
        typed.turn(true);
        assert_eq!(typed.now("你好12").as_deref(), Some("12"));
        assert_eq!(typed.now("你好").as_deref(), Some(""));
        // Taken back further, it is not there again with the next letter.
        assert_eq!(typed.now("你").as_deref(), Some(""));
        assert_eq!(typed.now("你3").as_deref(), Some("3"));
        // Another text in place of it all.
        assert_eq!(typed.now("45").as_deref(), Some("45"));
        assert_eq!(typed.now("4").as_deref(), Some("4"));
        typed.turn(true);
        assert_eq!(typed.now("").as_deref(), Some(""));
        assert_eq!(typed.now("4").as_deref(), Some("4"));
    }
}
