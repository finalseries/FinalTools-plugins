//! One window: its frame, its buttons and what is written in them. The content has a window of its own in it, drawn by its
//! [`Body`]; the buttons are Windows' own, so that the keyboard and a screen reader know them.
//!
//! What happens in a window is only written down here ([`Event`]) and done by [`crate::app`] afterwards: Windows calls in the
//! middle of whatever is asked of it.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::rc::Rc;

use windows::core::{w, Owned, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemServices::MK_CONTROL;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, GetSystemMetricsForDpi, SystemParametersInfoForDpi,
};
use windows::Win32::UI::Input::Ime::{ImmAssociateContext, HIMC};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::Touch::*;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::body::{Body, Hand, Menu, Own, NOTCH, OWN};
use crate::canvas::{Canvas, Painter, Tools};
use crate::desk::Id;
use crate::keys::Focus;
use crate::look::{Color, Look};
use crate::name::shorten;
use crate::place::{self, units, Layout, Rect, Size};
use crate::reader::Reader;
use crate::system::{self, Screen};

pub(crate) const CLASS: PCWSTR = w!("FinalTools.Preview");
const CONTENT: PCWSTR = w!("FinalTools.Preview.Content");

/// In the order Tab goes through them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Button {
    /// Of the content's own, with this number.
    Own(u8),
    /// What can be done about what is seen: look again, have it brought here.
    Act,
    Pin,
    Top,
    Full,
    Reload,
    Copy,
    Open,
    With,
    Least,
    Most,
    Close,
}

const ALL: [Button; 11 + OWN] = [
    Button::Own(0),
    Button::Own(1),
    Button::Own(2),
    Button::Own(3),
    Button::Own(4),
    Button::Own(5),
    Button::Own(6),
    Button::Own(7),
    Button::Pin,
    Button::Top,
    Button::Full,
    Button::Reload,
    Button::Copy,
    Button::Open,
    Button::With,
    Button::Act,
    Button::Least,
    Button::Most,
    Button::Close,
];

pub(crate) enum Event {
    Press(Id, Button),
    /// By Alt+F4, the taskbar, the menu of the window.
    Close(Id),
    /// It was moved or its size changed by the person, or that begins.
    Moving(Id, bool),
    Hand(Id, Hand),
    /// The content was drawn: what is written beside it may be about how.
    Drawn(Id),
    /// The canvas has to be another one.
    Lost,
    Front,
    Screens,
    Look,
}

thread_local! {
    static EVENTS: RefCell<VecDeque<Event>> = const { RefCell::new(VecDeque::new()) };
    /// The window that is told that there are some.
    static HUB: Cell<isize> = const { Cell::new(0) };
}

/// For whoever wakes this thread.
pub(crate) const WAKE: u32 = WM_APP;

pub(crate) fn told(event: Event) {
    EVENTS.with(|e| e.borrow_mut().push_back(event));
    wake(HUB.get());
}

pub(crate) fn next() -> Option<Event> {
    EVENTS.with(|e| e.borrow_mut().pop_front())
}

pub(crate) fn wake(hub: isize) {
    // SAFETY: posting to a window that is gone fails.
    let _ = unsafe { PostMessageW(Some(system::window(hub)), WAKE, WPARAM(0), LPARAM(0)) };
}

pub(crate) fn set_hub(hub: isize) {
    HUB.set(hub);
}

/// What is written in a window, all of it of one file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Text {
    pub name: String,
    pub path: String,
    pub notes: Vec<String>,
    /// What [`Button::Act`] says, if it is there.
    pub act: Option<&'static str>,
    pub pinned: bool,
    /// No more can be pinned.
    pub full: bool,
    /// Which of the others there is something to do for.
    pub reload: bool,
    pub copy: bool,
    pub open: bool,
}

struct Fonts {
    text: Owned<HFONT>,
    strong: Owned<HFONT>,
    signs: Owned<HFONT>,
    /// As large as Windows has them at the upper edge.
    small: Owned<HFONT>,
}

/// What the window's procedure and the rest share.
pub(crate) struct Pane {
    id: Id,
    window: Cell<HWND>,
    content: Cell<HWND>,
    tip: Cell<HWND>,
    reader: OnceCell<Reader>,
    buttons: RefCell<Vec<(Button, HWND)>>,
    dpi: Cell<u32>,
    look: Cell<Look>,
    fonts: RefCell<Option<Fonts>>,
    text: RefCell<Text>,
    /// What there is to say of it without what its content says of itself.
    notes: RefCell<Vec<String>>,
    /// Said for a while in place of where the file is.
    message: RefCell<Option<String>>,
    body: RefCell<Option<Box<dyn Body>>>,
    /// The buttons that has, and what is written beside them.
    own: RefCell<(Vec<Own>, String)>,
    /// Where the fingers were last, and how far from each other.
    fingers: Cell<(POINT, u64)>,
    canvas: RefCell<Option<Canvas>>,
    /// The last key or click was a key: only then the focus is marked.
    pub keyboard: Cell<bool>,
    hot: Cell<Option<Button>>,
    down: Cell<bool>,
    /// The mouse is moving it, or changing its size.
    pub moving: Cell<bool>,
    /// As it was put here last, if not by the person.
    put: Cell<Option<RECT>>,
    top: Cell<bool>,
    /// While it fills the screen: how it was before.
    before: Cell<Option<(RECT, WINDOW_STYLE)>>,
}

/// What two fingers do, and one or more: go up and down, to the sides, and on for a while. But not in one direction alone,
/// if it began in that. <https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-gestureconfig>
const APART: u32 = 1;
const MOVES: u32 = 1 | 2 | 4 | 16;
const GUTTER: u32 = 8;

const FRAME: WINDOW_STYLE = WINDOW_STYLE(WS_CAPTION.0 | WS_THICKFRAME.0);
const STYLE: WINDOW_STYLE =
    WINDOW_STYLE(FRAME.0 | WS_SYSMENU.0 | WS_MAXIMIZEBOX.0 | WS_CLIPCHILDREN.0);
const STAY: SET_WINDOW_POS_FLAGS =
    SET_WINDOW_POS_FLAGS(SWP_NOMOVE.0 | SWP_NOSIZE.0 | SWP_NOACTIVATE.0 | SWP_NOOWNERZORDER.0);

/// Once in a process.
pub(crate) fn register() -> windows::core::Result<()> {
    // SAFETY: the procedures live as long as the process, and the names too.
    unsafe {
        let how = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_STANDARD_CLASSES | ICC_TAB_CLASSES,
        };
        let _ = InitCommonControlsEx(&how);
        let module = GetModuleHandleW(None)?;
        let class = |name, style, procedure: WNDPROC| -> windows::core::Result<()> {
            let class = WNDCLASSW {
                style,
                lpfnWndProc: procedure,
                hInstance: module.into(),
                lpszClassName: name,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                hIcon: LoadIconW(None, IDI_APPLICATION)?,
                ..WNDCLASSW::default()
            };
            // There already, for the second time in a test.
            RegisterClassW(&class);
            Ok(())
        };
        class(CLASS, WNDCLASS_STYLES(0), Some(procedure))?;
        class(CONTENT, CS_DBLCLKS, Some(content_procedure))
    }
}

impl Pane {
    /// Makes the window. Nobody sees it yet.
    pub fn new(id: Id, look: Look, screen: Screen) -> windows::core::Result<Rc<Pane>> {
        let pane = Rc::new(Pane {
            id,
            window: Cell::default(),
            content: Cell::default(),
            tip: Cell::default(),
            reader: OnceCell::new(),
            buttons: RefCell::default(),
            dpi: Cell::new(screen.dpi),
            look: Cell::new(look),
            fonts: RefCell::default(),
            text: RefCell::default(),
            notes: RefCell::default(),
            message: RefCell::default(),
            body: RefCell::default(),
            own: RefCell::default(),
            fingers: Cell::default(),
            canvas: RefCell::default(),
            keyboard: Cell::new(false),
            hot: Cell::default(),
            down: Cell::default(),
            moving: Cell::default(),
            put: Cell::default(),
            top: Cell::default(),
            before: Cell::default(),
        });
        // SAFETY: the windows are this thread's. The procedures find what is shared with them until the window is gone, for
        // which they hold a count of it.
        unsafe {
            let module = GetModuleHandleW(None)?;
            let (x, y) = screen.work.middle();
            let window = CreateWindowExW(
                WS_EX_APPWINDOW,
                CLASS,
                None,
                STYLE,
                x,
                y,
                units(960, screen.dpi),
                units(640, screen.dpi),
                None,
                None,
                Some(module.into()),
                Some(Rc::into_raw(pane.clone()).cast()),
            )?;
            /// Takes down what is there of it, if not all can be made.
            struct Unfinished<'a>(&'a Pane);
            impl Drop for Unfinished<'_> {
                fn drop(&mut self) {
                    self.0.end();
                }
            }
            let unfinished = Unfinished(&pane);
            pane.dpi.set(GetDpiForWindow(window));
            // Nothing here moves for show.
            set(window, DWMWA_TRANSITIONS_FORCEDISABLED, 1);
            // Not `WS_TABSTOP`: which is next is told here, for some of them come and go.
            let child = |class, name: &str, style: u32| {
                let style = WINDOW_STYLE(WS_CHILD.0 | WS_CLIPSIBLINGS.0 | style);
                let name = HSTRING::from(name);
                let zero = CW_USEDEFAULT;
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    class,
                    &name,
                    style,
                    zero,
                    zero,
                    0,
                    0,
                    Some(window),
                    None,
                    Some(module.into()),
                    None,
                )
            };
            for (n, button) in ALL.into_iter().enumerate() {
                let made = child(w!("BUTTON"), "", BS_OWNERDRAW as u32)?;
                let data = Rc::as_ptr(&pane) as usize;
                let _ = SetWindowSubclass(made, Some(button_procedure), n, data);
                pane.buttons.borrow_mut().push((button, made));
            }
            let content = child(CONTENT, "", WS_VISIBLE.0)?;
            pane.content.set(content);
            let _ = pane.reader.set(Reader::new(content));
            // No key is for an input method where nothing is written.
            let _ = ImmAssociateContext(content, HIMC::default());
            for (_, button) in pane.buttons.borrow().iter() {
                let _ = ImmAssociateContext(*button, HIMC::default());
            }
            pane.make_tip(module.into());
            // Windows asks how much of it is its frame only when that may have changed.
            let how = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED;
            let _ = SetWindowPos(window, None, 0, 0, 0, 0, how);
            std::mem::forget(unfinished);
        }
        pane.dress();
        Ok(pane)
    }

    pub fn window(&self) -> isize {
        self.window.get().0 as isize
    }

    pub fn is_front(&self) -> bool {
        system::front() == self.window()
    }

    pub fn screen(&self) -> Screen {
        system::screen_of(self.window())
    }

    /// Ends it, and what of it Windows still knows.
    pub fn end(&self) {
        // Let go of before the window is.
        self.canvas.take();
        self.body.take();
        if let Some(reader) = self.reader.get() {
            reader.end();
        }
        // SAFETY: the window is this thread's.
        let _ = unsafe { DestroyWindow(self.window.get()) };
    }

    fn button(&self, button: Button) -> HWND {
        let all = self.buttons.borrow();
        let found = all.iter().find(|(b, _)| *b == button);
        found.map_or(HWND::default(), |(_, h)| *h)
    }

    /// The font, the colours and all that comes with the scale of the screen.
    fn dress(&self) {
        let (dpi, look) = (self.dpi.get(), self.look.get());
        *self.fonts.borrow_mut() = fonts(dpi);
        set(
            self.window.get(),
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            look.dark.into(),
        );
    }

    pub fn set_look(&self, look: Look) {
        self.look.set(look);
        self.dress();
        self.redraw();
        self.arrange();
    }

    fn redraw(&self) {
        // SAFETY: the window is this thread's.
        unsafe {
            let all = RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_NOERASE;
            let _ = RedrawWindow(Some(self.window.get()), None, None, all);
        }
    }

    pub fn redraw_content(&self) {
        // SAFETY: the window is this thread's.
        let _ = unsafe { InvalidateRect(Some(self.content.get()), None, false) };
    }

    pub fn with_body<T>(&self, how: impl FnOnce(&mut dyn Body) -> T) -> Option<T> {
        let mut body = self.body.borrow_mut();
        body.as_mut().map(|b| how(b.as_mut()))
    }

    /// The whole of what is seen, from one moment to the next.
    pub fn show(&self, mut text: Text, body: Option<Box<dyn Body>>) {
        if let Some(body) = body {
            *self.body.borrow_mut() = Some(body);
        }
        self.notes.borrow_mut().clone_from(&text.notes);
        let notes = self.with_body(|body| body.notes());
        text.notes.extend(notes.unwrap_or_default());
        let changed = *self.text.borrow() != text;
        if changed {
            let pinned = std::mem::replace(&mut *self.text.borrow_mut(), text).pinned;
            if self.text.borrow().pinned != pinned {
                self.can_be_least();
            }
            self.label();
        }
        self.name_content();
        if self.renew() {
            return;
        }
        if changed {
            self.arrange();
            self.redraw();
        } else {
            self.redraw_content();
        }
    }

    /// The buttons the content has of its own, what is written beside them and what it says of itself, as they are now. Whether
    /// more is to be drawn for that than one line.
    pub fn renew(&self) -> bool {
        let own = self.with_body(|body| ((body.buttons(), body.line()), body.notes()));
        let (own, notes) = own.unwrap_or_default();
        let notes = [self.notes.borrow().clone(), notes].concat();
        let is_noted = self.text.borrow().notes != notes;
        if is_noted {
            self.text.borrow_mut().notes = notes;
            self.name_content();
        }
        let had = self.has_own();
        let before = std::mem::replace(&mut *self.own.borrow_mut(), own);
        let now = self.own.borrow();
        if now.1 != before.1 {
            self.redraw_part(self.layout().own);
        }
        let changed = now.0 != before.0;
        drop(now);
        let changed = changed || had != self.has_own() || is_noted;
        if changed {
            self.label();
            self.arrange();
            self.redraw();
        }
        changed
    }

    fn has_own(&self) -> bool {
        let own = self.own.borrow();
        !own.0.is_empty() || !own.1.is_empty()
    }

    /// What the content is called for who does not see it: all that is written there.
    pub fn name_content(&self) {
        let says = {
            let (text, body) = (self.text.borrow(), self.body.borrow());
            let mut says = body.as_ref().map(|b| b.says()).unwrap_or_default();
            if !says.contains(&text.name) {
                says = format!("{}。{says}", text.name);
            }
            for note in &text.notes {
                says = format!("{says}。{note}");
            }
            if text.pinned {
                says.push_str("。已固定");
            }
            says
        };
        // Who reads the window aloud hears of each new name.
        if text_of(self.content.get()) != says {
            title(self.content.get(), &says);
        }
    }

    /// In place of where the file is, until it is something else or None.
    pub fn say(&self, message: Option<String>) {
        if *self.message.borrow() != message {
            *self.message.borrow_mut() = message;
            self.redraw_status();
        }
    }

    fn redraw_status(&self) {
        self.redraw_part(self.layout().status);
    }

    fn redraw_part(&self, part: Rect) {
        // SAFETY: the window is this thread's.
        let _ = unsafe { InvalidateRect(Some(self.window.get()), Some(&to_rect(part)), false) };
    }

    /// Tells a screen reader, without the focus going anywhere.
    pub fn announce(&self, says: &str) {
        if let Some(reader) = self.reader.get() {
            reader.say(says);
        }
    }

    pub fn says(&self) -> String {
        text_of(self.content.get())
    }

    /// Which buttons there are, what they are called, and what the window is called on the taskbar.
    fn label(&self) {
        let text = self.text.borrow().clone();
        let own = self.own.borrow().0.len();
        title(self.window.get(), &text.name);
        // SAFETY: the windows are this thread's.
        let focus = unsafe { GetFocus() };
        for (button, window) in self.buttons.borrow().iter().copied() {
            let there = match button {
                Button::Own(n) => usize::from(n) < own,
                Button::Act => text.act.is_some(),
                Button::Pin => !text.pinned,
                Button::Least => text.pinned,
                Button::Reload => text.reload,
                Button::Copy => text.copy,
                Button::Open | Button::With => text.open,
                Button::Most => !self.is_full(),
                _ => true,
            };
            if !there && focus == window {
                self.focus_content();
            }
            title(window, &self.name_of(button));
            // SAFETY: as above.
            let _ = unsafe { ShowWindow(window, if there { SW_SHOWNA } else { SW_HIDE }) };
        }
        self.tell_tip();
    }

    /// What a button does, how it is now, and its key.
    fn name_of(&self, button: Button) -> String {
        let text = self.text.borrow();
        let full = self.before.get().is_some();
        // SAFETY: only asks.
        let most = unsafe { IsZoomed(self.window.get()) }.as_bool();
        let own = self.own.borrow();
        let name = match button {
            Button::Own(n) => own.0.get(usize::from(n)).map_or("", |own| &own.name),
            Button::Act => text.act.unwrap_or_default(),
            Button::Pin if text.full => "固定：已达 6 个上限，请先关闭一个",
            Button::Pin => "固定：保留这个窗口，之后不能取消，只能关闭",
            Button::Top if self.top.get() => "置顶：已开启",
            Button::Top => "置顶：已关闭",
            Button::Full if full => "退出全屏（F11 或 Esc）",
            Button::Full => "全屏（F11）",
            Button::Reload => "重新加载（F5）",
            Button::Copy => "复制路径",
            Button::Open => "打开（Enter）",
            Button::With => "打开方式",
            Button::Least => "最小化",
            Button::Most if most => "还原",
            Button::Most => "最大化",
            Button::Close => "关闭（Esc）",
        };
        name.into()
    }

    fn layout(&self) -> Layout {
        let mut inside = RECT::default();
        // SAFETY: the window is this thread's.
        let _ = unsafe { GetClientRect(self.window.get(), &mut inside) };
        let text = self.text.borrow();
        let inside = system::rect(inside).size();
        place::layout(
            inside,
            text.notes.len() as i32,
            text.act.is_some(),
            self.has_own(),
            self.dpi.get(),
        )
    }

    /// Everything in its place.
    fn arrange(&self) {
        let (layout, dpi) = (self.layout(), self.dpi.get());
        let (size, gap) = (units(place::BUTTON, dpi), units(4, dpi));
        let most = self.before.get().is_none();
        let mut right = layout.name.w;
        let mut left = gap;
        let own = units(place::OWN, dpi);
        let mut own_right = layout.own.w - gap;
        for (button, window) in self.buttons.borrow().iter().rev().copied() {
            // SAFETY: the windows are this thread's.
            let there = unsafe { GetWindowLongPtrW(window, GWL_STYLE) } as u32 & WS_VISIBLE.0 != 0;
            if !there {
                continue;
            }
            let at = match button {
                Button::Own(_) => {
                    own_right -= own;
                    Rect {
                        x: own_right,
                        y: layout.own.y + (layout.own.h - own) / 2,
                        w: own,
                        h: own,
                    }
                }
                Button::Close | Button::Most | Button::Least => {
                    if button == Button::Most && !most {
                        // SAFETY: as above.
                        let _ = unsafe { ShowWindow(window, SW_HIDE) };
                        continue;
                    }
                    right -= size;
                    Rect {
                        x: right,
                        y: 0,
                        w: size,
                        h: layout.name.h,
                    }
                }
                Button::Act => {
                    let label = text_of(window);
                    let w = self.width(&label) + units(24, dpi);
                    let h = units(32, dpi).min(layout.notes.h);
                    Rect {
                        x: layout.notes.w - w - gap * 2,
                        y: layout.notes.y + (layout.notes.h - h) / 2,
                        w,
                        h,
                    }
                }
                _ => continue,
            };
            put(window, at);
        }
        for (button, window) in self.buttons.borrow().iter().copied() {
            // SAFETY: as above.
            let there = unsafe { GetWindowLongPtrW(window, GWL_STYLE) } as u32 & WS_VISIBLE.0 != 0;
            let tool = !matches!(
                button,
                Button::Close | Button::Most | Button::Least | Button::Act | Button::Own(_)
            );
            if there && tool {
                let h = size.min(layout.tools.h);
                let y = layout.tools.y + (layout.tools.h - h) / 2;
                put(
                    window,
                    Rect {
                        x: left,
                        y,
                        w: size,
                        h,
                    },
                );
                left += size;
            }
        }
        put(self.content.get(), layout.content);
        self.tell_tip();
    }

    fn width(&self, text: &str) -> i32 {
        let fonts = self.fonts.borrow();
        let Some(fonts) = fonts.as_ref() else {
            return 0;
        };
        measured(*fonts.text, |width| width(text))
    }

    // ---- the focus ----

    /// What of this window has the focus.
    pub fn focus(&self) -> Option<Focus> {
        // SAFETY: only asks.
        let focus = unsafe { GetFocus() };
        // SAFETY: only asks.
        if focus.is_invalid() || !unsafe { IsChild(self.window.get(), focus) }.as_bool() {
            return None;
        }
        Some(match system::class(focus.0 as isize).as_str() {
            "Button" => Focus::Button,
            "Edit" => Focus::Field,
            _ => Focus::Content,
        })
    }

    pub fn focused_button(&self) -> Option<Button> {
        // SAFETY: only asks.
        let focus = unsafe { GetFocus() };
        let all = self.buttons.borrow();
        all.iter().find(|(_, h)| *h == focus).map(|(b, _)| *b)
    }

    pub fn focus_content(&self) {
        // SAFETY: the window is this thread's.
        let _ = unsafe { SetFocus(Some(self.content.get())) };
    }

    /// From the content through all the buttons there are and back.
    pub fn focus_next(&self, back: bool) {
        self.keyboard.set(true);
        let all = self.buttons.borrow().clone();
        // SAFETY: the windows are this thread's.
        unsafe {
            let there = all
                .iter()
                .map(|(_, h)| *h)
                .filter(|h| IsWindowVisible(*h).as_bool());
            let ring: Vec<HWND> = [self.content.get()].into_iter().chain(there).collect();
            let at = ring.iter().position(|h| *h == GetFocus()).unwrap_or(0);
            let step = if back { ring.len() - 1 } else { 1 };
            let _ = SetFocus(Some(ring[(at + step) % ring.len()]));
        }
        self.redraw_content();
        self.redraw_status();
    }

    // ---- size and place ----

    /// How large it has to be for the content there is, when it has not been so large before.
    pub fn wanted(&self, screen: Screen, tools: &Rc<Tools>) -> Size {
        let (work, dpi) = (screen.work, screen.dpi);
        let text = self.text.borrow();
        let around = self.frame(dpi);
        let (notes, act) = (text.notes.len() as i32, text.act.is_some());
        let chrome = place::chrome(notes, act, self.has_own(), dpi);
        let around = Size {
            w: around.w,
            h: around.h + chrome,
        };
        let body = self.body.borrow();
        let Some(body) = body.as_ref() else {
            return place::plain(place::PLAIN, work, dpi);
        };
        if let Some((w, h)) = body.natural() {
            let size = Size {
                w: w.min(i32::MAX as u32 / 4) as i32,
                h: h.min(i32::MAX as u32 / 4) as i32,
            };
            return place::fit(size, around, work, dpi);
        }
        let look = self.look.get();
        let little = self.on_canvas(tools, |canvas| {
            body.height(&canvas.painter(&look), CARD as f32)
        });
        match little.flatten() {
            Some(height) => {
                let size = Size {
                    w: units(CARD, dpi) + around.w,
                    h: units(height.ceil() as i32, dpi) + around.h,
                };
                let least = Size {
                    h: units(CARD_HIGH, dpi),
                    ..size
                };
                place::plain(
                    Size {
                        h: size.h.max(least.h),
                        ..size
                    },
                    work,
                    dpi,
                )
            }
            None => {
                let size = Size {
                    w: units(place::PLAIN.w, dpi),
                    h: units(place::PLAIN.h, dpi),
                };
                place::plain(size, work, dpi)
            }
        }
    }

    /// What Windows has around the inside of the window, with the edges one can take hold of though one sees nothing.
    fn frame(&self, dpi: u32) -> Size {
        // SAFETY: only asks.
        let edge = unsafe {
            GetSystemMetricsForDpi(SM_CXFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
        };
        Size {
            w: 2 * edge,
            h: edge,
        }
    }

    pub fn rect(&self) -> Rect {
        let mut at = RECT::default();
        // SAFETY: only asks.
        let _ = unsafe { GetWindowRect(self.window.get(), &mut at) };
        system::rect(at)
    }

    /// Whether the person has put it where it is, or made it so large.
    pub fn is_theirs(&self) -> bool {
        // SAFETY: only asks.
        let most = unsafe { IsZoomed(self.window.get()) }.as_bool();
        let theirs = self
            .put
            .get()
            .is_some_and(|put| system::rect(put) != self.rect());
        most || self.is_full() || self.moving.get() || theirs
    }

    /// Puts it there, which is not the person's doing.
    pub fn put(&self, at: Rect) {
        // SAFETY: the window is this thread's.
        unsafe {
            let how = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
            let _ = SetWindowPos(self.window.get(), None, at.x, at.y, at.w, at.h, how);
        }
        // As it came to be: Windows may have moved it a little.
        self.put.set(Some(to_rect(self.rect())));
    }

    /// The screens are others now: all of it is to be on one of them.
    pub fn settle(&self) {
        let window = self.window.get();
        // SAFETY: the window is this thread's, and the structure says how long it is.
        unsafe {
            if IsIconic(window).as_bool() {
                let mut how = WINDOWPLACEMENT {
                    length: size_of::<WINDOWPLACEMENT>() as u32,
                    ..WINDOWPLACEMENT::default()
                };
                if GetWindowPlacement(window, &mut how).is_ok() {
                    let at = system::rect(how.rcNormalPosition);
                    let screen = system::screen_at(at.middle());
                    let to = place::inside_as_kept(at, screen.all, screen.work);
                    how.rcNormalPosition = to_rect(to);
                    let _ = SetWindowPlacement(window, &how);
                }
                return;
            }
            // Windows does it for one that is as large as can be.
            if IsZoomed(window).as_bool() {
                return;
            }
        }
        let theirs = self.is_theirs();
        let at = self.rect();
        let to = place::inside(at, self.screen().work);
        if to != at {
            self.put(to);
        }
        if theirs {
            // It is as large as they made it, but for that.
            self.put.set(Some(RECT::default()));
        }
    }

    /// Where the person left it, there may be nothing to take hold of.
    pub fn left(&self) {
        if self.is_full() {
            return;
        }
        // SAFETY: only asks.
        if unsafe { IsZoomed(self.window.get()) }.as_bool() {
            return;
        }
        let at = self.rect();
        let to = place::reachable(at, self.screen().work, self.dpi.get());
        if to != at {
            self.put(to);
            self.put.set(Some(RECT::default()));
        }
    }

    pub fn is_full(&self) -> bool {
        self.before.get().is_some()
    }

    /// All of the screen it is on, or as it was before.
    pub fn set_full(&self, full: bool) {
        let window = self.window.get();
        if full == self.is_full() {
            return;
        }
        let how = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_FRAMECHANGED;
        // SAFETY: the window is this thread's.
        unsafe {
            let style = WINDOW_STYLE(GetWindowLongPtrW(window, GWL_STYLE) as u32);
            let to = if let Some((at, frame)) = self.before.take() {
                SetWindowLongPtrW(window, GWL_STYLE, (style | frame).0 as isize);
                at
            } else {
                let at = to_rect(self.rect());
                self.before.set(Some((at, WINDOW_STYLE(style.0 & FRAME.0))));
                let bare = WINDOW_STYLE(style.0 & !FRAME.0);
                SetWindowLongPtrW(window, GWL_STYLE, bare.0 as isize);
                to_rect(self.screen().all)
            };
            let at = system::rect(to);
            let _ = SetWindowPos(window, None, at.x, at.y, at.w, at.h, how);
        }
        system::mark_full(self.window(), full);
        self.label();
        self.arrange();
        self.redraw();
    }

    pub fn turn_most(&self) {
        // SAFETY: the window is this thread's.
        unsafe {
            let most = IsZoomed(self.window.get()).as_bool();
            let _ = ShowWindow(
                self.window.get(),
                if most { SW_RESTORE } else { SW_MAXIMIZE },
            );
        }
    }

    pub fn make_least(&self) {
        // SAFETY: the window is this thread's.
        let _ = unsafe { ShowWindow(self.window.get(), SW_MINIMIZE) };
    }

    /// Only a pinned one can go to the taskbar: the other has to be where the selection is.
    fn can_be_least(&self) {
        // SAFETY: the window is this thread's.
        unsafe {
            let style = GetWindowLongPtrW(self.window.get(), GWL_STYLE) | WS_MINIMIZEBOX.0 as isize;
            SetWindowLongPtrW(self.window.get(), GWL_STYLE, style);
        }
    }

    /// Stays above the others, or no more.
    pub fn turn_top(&self) {
        let top = !self.top.get();
        self.top.set(top);
        let after = if top { HWND_TOPMOST } else { HWND_NOTOPMOST };
        // SAFETY: the window is this thread's.
        let _ = unsafe { SetWindowPos(self.window.get(), Some(after), 0, 0, 0, 0, STAY) };
        self.label();
        self.redraw();
    }

    /// Above what is in front, without the focus.
    pub fn raise(&self) {
        let window = self.window.get();
        let to = |after| {
            // SAFETY: the window is this thread's.
            let _ = unsafe { SetWindowPos(window, Some(after), 0, 0, 0, 0, STAY) };
        };
        // SAFETY: only asks.
        if unsafe { IsIconic(window) }.as_bool() {
            return;
        }
        // To go to the top as it is, a program has to be one that could take the focus. This way any can.
        to(HWND_TOPMOST);
        if !self.top.get() {
            to(HWND_NOTOPMOST);
        }
    }

    /// Has it be there and drawn, without the focus, and nobody sees it yet: that takes longer than all the rest.
    pub fn stand(&self) {
        let window = self.window.get();
        set(window, DWMWA_CLOAK, 1);
        // SAFETY: the window is this thread's.
        let _ = unsafe { ShowWindow(window, SW_SHOWNOACTIVATE) };
        self.raise();
        self.draw_now();
    }

    /// Has it seen for the first time, all at once.
    pub fn appear(&self) {
        let window = self.window.get();
        // Another one may have come to the front since.
        if !system::is_above(window.0 as isize, system::front()) {
            self.raise();
        }
        self.draw_now();
        set(window, DWMWA_CLOAK, 0);
    }

    fn draw_now(&self) {
        let now = RDW_UPDATENOW | RDW_ALLCHILDREN;
        // SAFETY: the window is this thread's.
        let _ = unsafe { RedrawWindow(Some(self.window.get()), None, None, now) };
    }

    // ---- drawing ----

    fn on_canvas<T>(&self, tools: &Rc<Tools>, how: impl FnOnce(&mut Canvas) -> T) -> Option<T> {
        let mut canvas = self.canvas.borrow_mut();
        if canvas.is_none() {
            *canvas = Canvas::new(tools.clone(), self.content.get()).ok();
        }
        canvas.as_mut().map(how)
    }

    /// Makes what the content is drawn on, unless it is there.
    pub fn prepare(&self, tools: &Rc<Tools>) {
        self.on_canvas(tools, |_| ());
    }

    pub fn lose_canvas(&self) {
        self.canvas.take();
    }

    fn draw_content(&self) {
        let mut size = RECT::default();
        // SAFETY: the window is this thread's.
        let _ = unsafe { GetClientRect(self.content.get(), &mut size) };
        let look = self.look.get();
        // SAFETY: only asks.
        let focused = self.keyboard.get() && unsafe { GetFocus() } == self.content.get();
        let (body, Ok(mut canvas)) = (self.body.borrow(), self.canvas.try_borrow_mut()) else {
            return;
        };
        let (Some(body), Some(canvas)) = (body.as_ref(), canvas.as_mut()) else {
            return;
        };
        let size = (size.right.max(0) as u32, size.bottom.max(0) as u32);
        let drawn = canvas.draw(size, self.dpi.get(), &look, |to, area| {
            body.draw(to, area);
            if focused {
                mark(to, area, look.mark);
            }
        });
        if drawn.is_err() {
            told(Event::Lost);
        }
        if let Some(reader) = self.reader.get() {
            let dot = |n: f32| (n * self.dpi.get() as f32 / 96.0).round() as i32;
            let place = |at: crate::body::Area| RECT {
                left: dot(at.x),
                top: dot(at.y),
                right: dot(at.x + at.w),
                bottom: dot(at.y + at.h),
            };
            let rows = body.rows().into_iter();
            reader.set(rows.map(|(says, at)| (says, place(at))).collect());
        }
        if body.due().is_some() || body.line() != self.own.borrow().1 {
            told(Event::Drawn(self.id));
        }
    }

    /// What is around the content.
    fn draw(&self, to: HDC) {
        let (layout, look, dpi) = (self.layout(), self.look.get(), self.dpi.get());
        let (fonts, text) = (self.fonts.borrow(), self.text.borrow());
        let Some(fonts) = fonts.as_ref() else {
            return;
        };
        let gap = units(12, dpi);
        let above = Rect {
            h: layout.content.y,
            ..layout.name
        };
        paint(to, above, look.back, |dc| {
            let mut x = gap;
            if text.pinned {
                let sign = Rect {
                    x,
                    w: units(20, dpi),
                    ..layout.name
                };
                write(dc, "\u{E840}", sign, *fonts.signs, look.text);
                x += units(24, dpi);
                let says = "已固定";
                let w = measured(*fonts.text, |width| width(says));
                let at = Rect {
                    x,
                    w,
                    ..layout.name
                };
                write(dc, says, at, *fonts.text, look.quiet);
                x += w + gap;
            }
            let buttons = 2 + i32::from(text.pinned) - i32::from(self.is_full());
            let room = layout.name.w - x - buttons * units(place::BUTTON, dpi) - units(4, dpi);
            let at = Rect {
                x,
                w: room.max(0),
                ..layout.name
            };
            let name = measured(*fonts.strong, |width| shorten(&text.name, at.w, width));
            write(dc, &name, at, *fonts.strong, look.text);
            let mut y = layout.notes.y + units(4, dpi);
            let act = self.button(Button::Act);
            let taken = if text.act.is_some() {
                rect_in(act, self.window.get()).w + gap
            } else {
                0
            };
            for note in &text.notes {
                let at = Rect {
                    x: gap,
                    y,
                    w: (layout.notes.w - 2 * gap - taken).max(0),
                    h: units(22, dpi),
                };
                let note = measured(*fonts.text, |width| shorten(note, at.w, width));
                write(dc, &note, at, *fonts.text, look.text);
                y += at.h;
            }
            line(dc, layout.content.y - 1, layout.name.w, look.line);
        });
        paint(to, layout.own, look.back, |dc| {
            let own = self.own.borrow();
            line(dc, layout.own.y, layout.own.w, look.line);
            let taken = own.0.len() as i32 * units(place::OWN, dpi) + units(4, dpi);
            let at = Rect {
                x: gap,
                w: (layout.own.w - 2 * gap - taken).max(0),
                ..layout.own
            };
            let says = measured(*fonts.text, |width| shorten(&own.1, at.w, width));
            write(dc, &says, at, *fonts.text, look.text);
        });
        paint(to, layout.status, look.back, |dc| {
            line(dc, layout.status.y, layout.status.w, look.line);
            let at = Rect {
                x: gap,
                w: (layout.status.w - 2 * gap).max(0),
                ..layout.status
            };
            let message = self.message.borrow();
            let hint = match self.focused_button() {
                Some(button) if self.keyboard.get() => Some(self.name_of(button)),
                _ => None,
            };
            let (says, with) = match (message.as_ref(), &hint) {
                (Some(message), _) => (message, look.text),
                (None, Some(hint)) => (hint, look.text),
                (None, None) => (&text.path, look.quiet),
            };
            let says = measured(*fonts.text, |width| shorten(says, at.w, width));
            write(dc, &says, at, *fonts.text, with);
        });
    }

    fn draw_button(&self, button: Button, item: &DRAWITEMSTRUCT) {
        let look = self.look.get();
        let (fonts, text) = (self.fonts.borrow(), self.text.borrow());
        let Some(fonts) = fonts.as_ref() else {
            return;
        };
        let at = system::rect(item.rcItem);
        let pressed = item.itemState.0 & ODS_SELECTED.0 != 0;
        let hot = pressed || self.hot.get() == Some(button);
        let on = match button {
            Button::Top => self.top.get(),
            Button::Own(n) => {
                let own = self.own.borrow();
                own.0.get(usize::from(n)).is_some_and(|own| own.on)
            }
            _ => false,
        };
        let dim = button == Button::Pin && text.full;
        let (back, with) = match (on, hot) {
            (true, _) => (look.on, look.on_on),
            (_, true) => (look.hot, look.on_hot),
            _ => (look.back, if dim { look.dim } else { look.text }),
        };
        paint(item.hDC, at, back, |dc| {
            if button == Button::Act {
                if !hot {
                    frame(dc, at, 1, look.quiet);
                }
                let label = text.act.unwrap_or_default();
                write_in_the_middle(dc, label, at, *fonts.text, with);
            } else {
                let sign = self.sign(button);
                let font = match button {
                    // Those of the font are in the part for private use.
                    Button::Own(_) if sign.is_ascii() => *fonts.text,
                    Button::Least | Button::Most | Button::Close => *fonts.small,
                    _ => *fonts.signs,
                };
                write_in_the_middle(dc, sign, at, font, with);
            }
            if item.itemState.0 & ODS_FOCUS.0 != 0 && self.keyboard.get() {
                let mark = if on || hot { with } else { look.mark };
                frame(dc, at, units(2, self.dpi.get()), mark);
            }
        });
    }

    /// In the font of signs that Windows has: <https://learn.microsoft.com/en-us/windows/apps/design/style/segoe-fluent-icons-font>
    fn sign(&self, button: Button) -> &'static str {
        // SAFETY: only asks.
        let most = unsafe { IsZoomed(self.window.get()) }.as_bool();
        match button {
            Button::Own(n) => {
                let own = self.own.borrow();
                own.0.get(usize::from(n)).map_or("", |own| own.sign)
            }
            Button::Act => "",
            Button::Pin => "\u{E718}",
            Button::Top => "\u{E74A}",
            Button::Full if self.is_full() => "\u{E73F}",
            Button::Full => "\u{E740}",
            Button::Reload => "\u{E72C}",
            Button::Copy => "\u{E8C8}",
            Button::Open => "\u{E8E5}",
            Button::With => "\u{E7AC}",
            Button::Least => "\u{E921}",
            Button::Most if most => "\u{E923}",
            Button::Most => "\u{E922}",
            Button::Close => "\u{E8BB}",
        }
    }

    fn set_hot(&self, hot: Option<Button>) {
        let before = self.hot.replace(hot);
        if before == hot {
            return;
        }
        for button in [before, hot].into_iter().flatten() {
            // SAFETY: the window is this thread's.
            let _ = unsafe { InvalidateRect(Some(self.button(button)), None, false) };
        }
    }

    // ---- what is written at the mouse ----

    fn make_tip(&self, module: HINSTANCE) {
        let window = self.window.get();
        // SAFETY: the windows are this thread's.
        unsafe {
            let style = WS_POPUP.0 | TTS_ALWAYSTIP | TTS_NOPREFIX | TTS_NOANIMATE | TTS_NOFADE;
            let tip = CreateWindowExW(
                WS_EX_TOPMOST,
                TOOLTIPS_CLASSW,
                None,
                WINDOW_STYLE(style),
                0,
                0,
                0,
                0,
                Some(window),
                None,
                Some(module),
                None,
            );
            let Ok(tip) = tip else {
                return;
            };
            self.tip.set(tip);
            for tool in self.tools() {
                let mut text = [0];
                let tool = info(window, tool, &mut text);
                SendMessageW(
                    tip,
                    TTM_ADDTOOLW,
                    None,
                    Some(LPARAM(&raw const tool as isize)),
                );
            }
        }
    }

    /// The buttons, and the line that says where the file is.
    fn tools(&self) -> Vec<Option<HWND>> {
        let buttons = self.buttons.borrow();
        let buttons = buttons.iter().map(|(_, h)| Some(*h));
        buttons.chain([None]).collect()
    }

    fn tell_tip(&self) {
        let (window, tip, dpi) = (self.window.get(), self.tip.get(), self.dpi.get());
        for tool in self.tools() {
            let text = match tool {
                Some(button) => text_of(button),
                None => self.text.borrow().path.clone(),
            };
            let mut text: Vec<u16> = text.encode_utf16().chain([0]).collect();
            let mut told = info(window, tool, &mut text);
            told.rect = to_rect(self.layout().status);
            let told = Some(LPARAM(&raw const told as isize));
            // SAFETY: the structure and the text in it outlive the calls, which copy them.
            unsafe {
                SendMessageW(
                    tip,
                    TTM_SETMAXTIPWIDTH,
                    None,
                    Some(LPARAM(units(600, dpi) as isize)),
                );
                SendMessageW(tip, TTM_UPDATETIPTEXTW, None, told);
                if tool.is_none() {
                    SendMessageW(tip, TTM_NEWTOOLRECTW, None, told);
                }
            }
        }
    }

    // ---- what Windows says ----

    /// None is for Windows to do.
    fn hear(&self, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        const DONE: Option<LRESULT> = Some(LRESULT(0));
        let window = self.window.get();
        match message {
            WM_NCCALCSIZE if w.0 != 0 => {
                // SAFETY: for this message it points to such a structure.
                unsafe { self.calculate(l) };
                DONE
            }
            WM_NCHITTEST => Some(LRESULT(self.hit(w, l) as isize)),
            WM_NCMOUSEMOVE | WM_NCLBUTTONDOWN | WM_NCLBUTTONUP | WM_NCLBUTTONDBLCLK
                if w.0 as u32 == HTMAXBUTTON =>
            {
                match message {
                    WM_NCMOUSEMOVE => {
                        self.set_hot(Some(Button::Most));
                        track(window, TME_LEAVE | TME_NONCLIENT);
                    }
                    WM_NCLBUTTONDOWN => self.down.set(true),
                    WM_NCLBUTTONUP if self.down.take() => {
                        told(Event::Press(self.id, Button::Most));
                    }
                    _ => {}
                }
                DONE
            }
            WM_NCMOUSEMOVE | WM_NCMOUSELEAVE => {
                self.set_hot(None);
                self.down.set(false);
                None
            }
            WM_ERASEBKGND => Some(LRESULT(1)),
            WM_PAINT => {
                let mut how = PAINTSTRUCT::default();
                // SAFETY: the window is this thread's, and the one ends what the other begins.
                unsafe {
                    let to = BeginPaint(window, &mut how);
                    self.draw(to);
                    let _ = EndPaint(window, &how);
                }
                DONE
            }
            WM_DRAWITEM => {
                // SAFETY: for this message it points to such a structure.
                let item = unsafe { &*(l.0 as *const DRAWITEMSTRUCT) };
                let button = self
                    .buttons
                    .borrow()
                    .iter()
                    .find(|b| b.1 == item.hwndItem)
                    .copied();
                if let Some((button, _)) = button {
                    self.draw_button(button, item);
                }
                Some(LRESULT(1))
            }
            WM_COMMAND if (w.0 >> 16) as u32 == BN_CLICKED => {
                let all = self.buttons.borrow();
                if let Some((button, _)) = all.iter().find(|b| b.1 .0 as isize == l.0) {
                    told(Event::Press(self.id, *button));
                }
                DONE
            }
            WM_ACTIVATE => {
                if w.0 & 0xFFFF != 0 && (w.0 >> 16) == 0 {
                    // By the mouse, or else by keys.
                    self.keyboard.set(w.0 & 0xFFFF != WA_CLICKACTIVE as usize);
                    self.focus_content();
                }
                told(Event::Front);
                DONE
            }
            WM_SETFOCUS => {
                self.focus_content();
                DONE
            }
            WM_SIZE => {
                if w.0 as u32 != SIZE_MINIMIZED {
                    title(self.button(Button::Most), &self.name_of(Button::Most));
                    self.arrange();
                    self.redraw();
                }
                DONE
            }
            WM_ENTERSIZEMOVE | WM_EXITSIZEMOVE => {
                self.moving.set(message == WM_ENTERSIZEMOVE);
                told(Event::Moving(self.id, message == WM_ENTERSIZEMOVE));
                DONE
            }
            WM_GETMINMAXINFO => {
                let least = place::LEAST;
                let work = system::screen_of(self.window()).work;
                // SAFETY: for this message it points to such a structure.
                let how = unsafe { &mut *(l.0 as *mut MINMAXINFO) };
                how.ptMinTrackSize = POINT {
                    x: units(least.w, self.dpi.get()).min(work.w),
                    y: units(least.h, self.dpi.get()).min(work.h),
                };
                DONE
            }
            WM_DPICHANGED => {
                let theirs = self.is_theirs();
                self.dpi.set((w.0 & 0xFFFF) as u32);
                self.dress();
                // SAFETY: for this message it points to such a structure.
                let to = system::rect(unsafe { *(l.0 as *const RECT) });
                let kept = self.put.get();
                self.put(to);
                if theirs {
                    self.put.set(kept);
                }
                self.arrange();
                self.redraw();
                DONE
            }
            WM_CLOSE => {
                told(Event::Close(self.id));
                DONE
            }
            // Over the name or a button it is for the content as well.
            WM_MOUSEWHEEL => {
                self.wheel(w, l);
                DONE
            }
            WM_MOUSEHWHEEL => {
                self.wheel_aside(w);
                DONE
            }
            _ => None,
        }
    }

    fn wheel(&self, w: WPARAM, l: LPARAM) {
        let at = self.on_content(point(l));
        self.hand(Hand::Wheel {
            at,
            notches: notches(w),
            ctrl: w.0 as u32 & MK_CONTROL.0 != 0,
        });
    }

    /// To the right the content goes to the left, as under a finger.
    fn wheel_aside(&self, w: WPARAM) {
        self.hand(Hand::Pan(-notches(w) * NOTCH, 0.0));
    }

    /// Has the person choose, at the button: the number of what it was, if anything. Until then Windows does all the rest there
    /// is to do on this thread, so nobody has anything of the windows borrowed meanwhile.
    pub fn choose(&self, menu: &Menu) -> Option<usize> {
        let button = self.button(Button::Own(menu.button as u8));
        // SAFETY: the windows are this thread's, the texts outlive the calls, and the menu is let go of.
        unsafe {
            let made = CreatePopupMenu().ok()?;
            for (n, choice) in menu.choices.iter().enumerate() {
                let choice = HSTRING::from(choice.replace('&', "&&"));
                let _ = AppendMenuW(made, MF_STRING, n + 1, &choice);
            }
            let last = menu.choices.len() as u32;
            if let Some(now) = menu.now {
                let _ = CheckMenuRadioItem(made, 1, last, now as u32 + 1, MF_BYCOMMAND.0);
            }
            let mut at = RECT::default();
            let _ = GetWindowRect(button, &mut at);
            let how = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTALIGN | TPM_BOTTOMALIGN;
            // It opens beside the button, not on it.
            let not = TPMPARAMS {
                cbSize: size_of::<TPMPARAMS>() as u32,
                rcExclude: at,
            };
            let window = self.window.get();
            let chosen =
                TrackPopupMenuEx(made, how.0, at.right, at.top, window, Some(&raw const not)).0;
            let _ = DestroyMenu(made);
            usize::try_from(chosen).ok()?.checked_sub(1)
        }
    }

    fn hand(&self, hand: Hand) {
        told(Event::Hand(self.id, hand));
    }

    /// In units of the content, from dots of it.
    fn in_units(&self, at: POINT) -> (f32, f32) {
        let unit = 96.0 / self.dpi.get() as f32;
        (at.x as f32 * unit, at.y as f32 * unit)
    }

    /// The same from dots of the screen, and as near to it as is on the content.
    fn on_content(&self, mut at: POINT) -> (f32, f32) {
        let mut inside = RECT::default();
        // SAFETY: the window is this thread's.
        unsafe {
            let _ = ScreenToClient(self.content.get(), &mut at);
            let _ = GetClientRect(self.content.get(), &mut inside);
        }
        self.in_units(POINT {
            x: at.x.clamp(0, inside.right.max(0)),
            y: at.y.clamp(0, inside.bottom.max(0)),
        })
    }

    /// Whether these fingers do something here. <https://learn.microsoft.com/en-us/windows/win32/wintouch/wm-gesture>
    fn fingers(&self, l: LPARAM) -> bool {
        let handle = HGESTUREINFO(l.0 as _);
        let mut how = GESTUREINFO {
            cbSize: size_of::<GESTUREINFO>() as u32,
            ..GESTUREINFO::default()
        };
        // SAFETY: the structure says how long it is, and what came with the message is closed only if it was for here.
        unsafe {
            if GetGestureInfo(handle, &mut how).is_err()
                || ![GID_PAN.0, GID_ZOOM.0].contains(&how.dwID)
            {
                return false;
            }
            let _ = CloseGestureInfoHandle(handle);
        }
        let to = POINT {
            x: how.ptsLocation.x.into(),
            y: how.ptsLocation.y.into(),
        };
        let apart = how.ullArguments & 0xFFFF_FFFF;
        let (from, were) = self.fingers.replace((to, apart));
        if how.dwFlags & GF_BEGIN != 0 {
            return true;
        }
        let by = POINT {
            x: to.x - from.x,
            y: to.y - from.y,
        };
        if (by.x, by.y) != (0, 0) {
            let (x, y) = self.in_units(by);
            self.hand(Hand::Pan(x, y));
        }
        if how.dwID == GID_ZOOM.0 && were > 0 && apart > 0 && apart != were {
            let at = self.on_content(to);
            let times = apart as f32 / were as f32;
            self.hand(Hand::Pinch { at, times });
        }
        true
    }

    /// The inside goes up to the upper edge; the other three are as Windows has them.
    ///
    /// # Safety
    /// `l` is what came with `WM_NCCALCSIZE`.
    unsafe fn calculate(&self, l: LPARAM) {
        let window = self.window.get();
        if self.is_full() {
            return;
        }
        // SAFETY: as the caller says. Windows writes to it too, so nothing here has it for itself meanwhile.
        unsafe {
            let inside = &raw mut (*(l.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0];
            let top = (*inside).top;
            DefWindowProcW(window, WM_NCCALCSIZE, WPARAM(1), l);
            (*inside).top = top;
            if IsZoomed(window).as_bool() {
                // Windows makes it larger than the screen by its edges.
                (*inside).top += self.frame(self.dpi.get()).h;
                let screen = system::screen_of(self.window());
                if screen.work == screen.all {
                    // A taskbar that hides comes only if there is some of the screen left.
                    (*inside).bottom -= 2;
                }
            }
        }
    }

    /// What of the window is there, for the mouse.
    fn hit(&self, w: WPARAM, l: LPARAM) -> u32 {
        let window = self.window.get();
        let mut at = point(l);
        // SAFETY: the window is this thread's.
        let (edge, most) = unsafe {
            let edge = DefWindowProcW(window, WM_NCHITTEST, w, l).0 as u32;
            let _ = ScreenToClient(window, &mut at);
            (edge, IsZoomed(window).as_bool())
        };
        if edge != HTCLIENT {
            return edge;
        }
        let layout = self.layout();
        let has = |r: Rect| at.x >= r.x && at.x < r.x + r.w && at.y >= r.y && at.y < r.y + r.h;
        if !self.is_full() {
            if has(rect_in(self.button(Button::Most), window)) {
                return HTMAXBUTTON;
            }
            let dpi = self.dpi.get();
            if !most && at.y < units(6, dpi) {
                let corner = units(12, dpi);
                return match at.x {
                    x if x < corner => HTTOPLEFT,
                    x if x >= layout.name.w - corner => HTTOPRIGHT,
                    _ => HTTOP,
                };
            }
            if has(layout.name) || has(layout.tools) {
                return HTCAPTION;
            }
        }
        HTCLIENT
    }
}

/// Of a card, in units.
const CARD: i32 = 460;
const CARD_HIGH: i32 = 280;

fn info(window: HWND, tool: Option<HWND>, text: &mut [u16]) -> TTTOOLINFOW {
    TTTOOLINFOW {
        // Without the last field, which only the newer of the two libraries knows.
        cbSize: (size_of::<TTTOOLINFOW>() - size_of::<*const c_void>()) as u32,
        uFlags: if tool.is_some() {
            TTF_IDISHWND | TTF_SUBCLASS
        } else {
            TTF_SUBCLASS
        },
        hwnd: window,
        uId: tool.map_or(1, |tool| tool.0 as usize),
        lpszText: PWSTR(text.as_mut_ptr()),
        ..TTTOOLINFOW::default()
    }
}

fn mark(to: &Painter, area: crate::body::Area, with: Color) {
    use crate::body::Area;
    let Area { x, y, w, h } = area;
    for side in [
        Area { x, y, w, h: 2.0 },
        Area {
            x,
            y: y + h - 2.0,
            w,
            h: 2.0,
        },
        Area { x, y, w: 2.0, h },
        Area {
            x: x + w - 2.0,
            y,
            w: 2.0,
            h,
        },
    ] {
        to.fill(side, with);
    }
}

fn notches(w: WPARAM) -> f32 {
    f32::from((w.0 >> 16) as i16) / WHEEL_DELTA as f32
}

fn point(l: LPARAM) -> POINT {
    POINT {
        x: i32::from(l.0 as i16),
        y: i32::from((l.0 >> 16) as i16),
    }
}

fn to_rect(at: Rect) -> RECT {
    RECT {
        left: at.x,
        top: at.y,
        right: at.x + at.w,
        bottom: at.y + at.h,
    }
}

/// Where a window is inside of the one it is in.
fn rect_in(window: HWND, of: HWND) -> Rect {
    let mut at = RECT::default();
    // SAFETY: only asks; the two corners are as two points one after another.
    unsafe {
        let _ = GetWindowRect(window, &mut at);
        let mut corner = POINT {
            x: at.left,
            y: at.top,
        };
        let _ = ScreenToClient(of, &mut corner);
        let size = system::rect(at);
        Rect {
            x: corner.x,
            y: corner.y,
            ..size
        }
    }
}

fn put(window: HWND, at: Rect) {
    // SAFETY: the window is this thread's.
    unsafe {
        let how = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOCOPYBITS;
        let _ = SetWindowPos(window, None, at.x, at.y, at.w, at.h, how);
    }
}

fn set(window: HWND, what: DWMWINDOWATTRIBUTE, to: i32) {
    // SAFETY: the number is as long as is said, and outlives the call.
    let _ = unsafe { DwmSetWindowAttribute(window, what, (&raw const to).cast(), 4) };
}

fn title(window: HWND, text: &str) {
    if text_of(window) != text {
        // SAFETY: the window is this thread's.
        let _ = unsafe { SetWindowTextW(window, &HSTRING::from(text)) };
    }
}

fn text_of(window: HWND) -> String {
    // SAFETY: the window is this thread's; no more is written than there is room for.
    unsafe {
        let mut text = vec![0; GetWindowTextLengthW(window).max(0) as usize + 1];
        let length = GetWindowTextW(window, &mut text);
        String::from_utf16_lossy(&text[..length.max(0) as usize])
    }
}

fn track(window: HWND, what: TRACKMOUSEEVENT_FLAGS) {
    let mut how = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: what,
        hwndTrack: window,
        dwHoverTime: 0,
    };
    // SAFETY: the structure says how long it is.
    let _ = unsafe { TrackMouseEvent(&mut how) };
}

/// The font Windows writes its own windows in, a heavier one, and one of signs.
fn fonts(dpi: u32) -> Option<Fonts> {
    // SAFETY: the structure says how long it is and outlives the call; the fonts are owned at once.
    unsafe {
        let mut all = NONCLIENTMETRICSW {
            cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
            ..NONCLIENTMETRICSW::default()
        };
        let to = Some((&raw mut all).cast());
        SystemParametersInfoForDpi(SPI_GETNONCLIENTMETRICS.0, all.cbSize, to, 0, dpi).ok()?;
        let make = |font: &LOGFONTW| Owned::new(CreateFontIndirectW(font));
        let text = all.lfMessageFont;
        let strong = LOGFONTW {
            lfWeight: FW_SEMIBOLD.0 as i32,
            ..text
        };
        let signs = |name: &str, size| {
            let mut font = LOGFONTW {
                lfHeight: -units(size, dpi),
                lfQuality: ANTIALIASED_QUALITY,
                ..LOGFONTW::default()
            };
            for (to, c) in font.lfFaceName.iter_mut().zip(name.encode_utf16()) {
                *to = c;
            }
            make(&font)
        };
        // Windows 10 has the older of the two only.
        let mut name = "Segoe Fluent Icons";
        if face(*signs(name, 16)) != name {
            name = "Segoe MDL2 Assets";
        }
        Some(Fonts {
            text: make(&text),
            strong: make(&strong),
            signs: signs(name, 16),
            small: signs(name, 10),
        })
    }
}

/// Which font Windows takes for this one.
fn face(font: HFONT) -> String {
    let mut name = [0; 64];
    // SAFETY: no more is written than there is room for, and the context is as it was in the end.
    let length = unsafe {
        let dc = GetDC(None);
        let before = SelectObject(dc, font.into());
        let length = GetTextFaceW(dc, Some(&mut name));
        SelectObject(dc, before);
        ReleaseDC(None, dc);
        length
    };
    let name = &name[..length.max(0) as usize];
    String::from_utf16_lossy(name.split(|c| *c == 0).next().unwrap_or(name))
}

/// `how` is told what measures a text in this font.
fn measured<T>(font: HFONT, how: impl FnOnce(&dyn Fn(&str) -> i32) -> T) -> T {
    // SAFETY: the context is as it was in the end, and let go of.
    unsafe {
        let dc = GetDC(None);
        let before = SelectObject(dc, font.into());
        let done = how(&|text| {
            let text: Vec<u16> = text.encode_utf16().collect();
            let mut size = SIZE::default();
            let _ = GetTextExtentPoint32W(dc, &text, &mut size);
            size.cx
        });
        SelectObject(dc, before);
        ReleaseDC(None, dc);
        done
    }
}

/// Draws a part of the window aside and has it seen at once.
fn paint(to: HDC, at: Rect, back: Color, how: impl FnOnce(HDC)) {
    if at.w <= 0 || at.h <= 0 {
        return;
    }
    // SAFETY: what is made is let go of, after it is no more in the context.
    unsafe {
        let aside = CreateCompatibleDC(Some(to));
        let picture = CreateCompatibleBitmap(to, at.w, at.h);
        let before = SelectObject(aside, picture.into());
        let _ = SetViewportOrgEx(aside, -at.x, -at.y, None);
        fill(aside, to_rect(at), back);
        SetBkMode(aside, TRANSPARENT);
        how(aside);
        let _ = BitBlt(to, at.x, at.y, at.w, at.h, Some(aside), at.x, at.y, SRCCOPY);
        SelectObject(aside, before);
        let _ = DeleteObject(picture.into());
        let _ = DeleteDC(aside);
    }
}

fn fill(dc: HDC, at: RECT, Color(r, g, b): Color) {
    let color = COLORREF(u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16);
    // SAFETY: the brush is let go of.
    unsafe {
        let brush = Owned::new(CreateSolidBrush(color));
        FillRect(dc, &at, *brush);
    }
}

fn line(dc: HDC, y: i32, w: i32, with: Color) {
    fill(dc, to_rect(Rect { x: 0, y, w, h: 1 }), with);
}

fn frame(dc: HDC, at: Rect, thick: i32, with: Color) {
    let Rect { x, y, w, h } = at;
    for side in [
        Rect { x, y, w, h: thick },
        Rect {
            x,
            y: y + h - thick,
            w,
            h: thick,
        },
        Rect { x, y, w: thick, h },
        Rect {
            x: x + w - thick,
            y,
            w: thick,
            h,
        },
    ] {
        fill(dc, to_rect(side), with);
    }
}

fn write(dc: HDC, text: &str, at: Rect, font: HFONT, with: Color) {
    write_so(dc, text, at, font, with, DT_LEFT);
}

fn write_in_the_middle(dc: HDC, text: &str, at: Rect, font: HFONT, with: Color) {
    write_so(dc, text, at, font, with, DT_CENTER);
}

fn write_so(
    dc: HDC,
    text: &str,
    at: Rect,
    font: HFONT,
    Color(r, g, b): Color,
    how: DRAW_TEXT_FORMAT,
) {
    if text.is_empty() {
        return;
    }
    let mut text: Vec<u16> = text.encode_utf16().collect();
    let how = how | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX;
    // SAFETY: the context has the font only as long as this.
    unsafe {
        let before = SelectObject(dc, font.into());
        SetTextColor(
            dc,
            COLORREF(u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16),
        );
        DrawTextW(dc, &mut text, &mut to_rect(at), how);
        SelectObject(dc, before);
    }
}

// ---- the procedures ----

/// What belongs to this window, as long as there is one.
///
/// # Safety
/// The window is of [`CLASS`], and of this thread.
unsafe fn of(window: HWND) -> Option<Rc<Pane>> {
    // SAFETY: what is kept there is a count of it that `into_raw` gave, until the window is gone.
    unsafe {
        let pane = GetWindowLongPtrW(window, GWLP_USERDATA) as *const Pane;
        if pane.is_null() {
            return None;
        }
        Rc::increment_strong_count(pane);
        Some(Rc::from_raw(pane))
    }
}

extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: the window is of this class; what comes with the first message is what was given to make it, and the last one
    // takes it back.
    unsafe {
        if message == WM_NCCREATE {
            let pane = (*(l.0 as *const CREATESTRUCTW)).lpCreateParams as *const Pane;
            (*pane).window.set(window);
            SetWindowLongPtrW(window, GWLP_USERDATA, pane as isize);
        }
        if message == WM_NCDESTROY {
            let pane = SetWindowLongPtrW(window, GWLP_USERDATA, 0) as *const Pane;
            if !pane.is_null() {
                drop(Rc::from_raw(pane));
            }
        }
        let heard = of(window).and_then(|pane| pane.hear(message, w, l));
        heard.unwrap_or_else(|| DefWindowProcW(window, message, w, l))
    }
}

extern "system" fn content_procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: the window it is in is of `CLASS`.
    unsafe {
        let pane = GetParent(window).ok().and_then(|parent| of(parent));
        let Some(pane) = pane else {
            return DefWindowProcW(window, message, w, l);
        };
        match message {
            WM_GETOBJECT => {
                let answer = pane.reader.get().and_then(|reader| reader.answer(w, l));
                answer.unwrap_or_else(|| DefWindowProcW(window, message, w, l))
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                pane.draw_content();
                let _ = ValidateRect(Some(window), None);
                LRESULT(0)
            }
            WM_SIZE => {
                // Before the frame of the new size is seen.
                pane.draw_content();
                LRESULT(0)
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                pane.keyboard.set(false);
                let _ = SetFocus(Some(window));
                pane.redraw_content();
                let (x, y) = pane.in_units(point(l));
                if message == WM_LBUTTONDOWN {
                    SetCapture(window);
                    pane.hand(Hand::Down(x, y));
                } else {
                    pane.hand(Hand::Twice(x, y));
                }
                LRESULT(0)
            }
            WM_MOUSEMOVE if GetCapture() == window => {
                let (x, y) = pane.in_units(point(l));
                pane.hand(Hand::Move(x, y));
                LRESULT(0)
            }
            WM_LBUTTONUP if GetCapture() == window => {
                let _ = ReleaseCapture();
                LRESULT(0)
            }
            // Let go of, or taken away.
            WM_CAPTURECHANGED => {
                pane.hand(Hand::Up);
                LRESULT(0)
            }
            WM_GESTURENOTIFY => {
                let config = |id, wants, not| GESTURECONFIG {
                    dwID: id,
                    dwWant: wants,
                    dwBlock: not,
                };
                let all = [config(GID_ZOOM, APART, 0), config(GID_PAN, MOVES, GUTTER)];
                let size = size_of::<GESTURECONFIG>() as u32;
                let _ = SetGestureConfig(window, 0, &all, size);
                DefWindowProcW(window, message, w, l)
            }
            WM_GESTURE if pane.fingers(l) => LRESULT(0),
            WM_SETFOCUS | WM_KILLFOCUS => {
                pane.redraw_content();
                pane.redraw_status();
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                pane.wheel(w, l);
                LRESULT(0)
            }
            WM_MOUSEHWHEEL => {
                pane.wheel_aside(w);
                // As this message wants it.
                LRESULT(1)
            }
            _ => DefWindowProcW(window, message, w, l),
        }
    }
}

/// For a button, after Windows' own.
extern "system" fn button_procedure(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    button: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: the window it is in is of `CLASS`.
    unsafe {
        let pane = GetParent(window).ok().and_then(|parent| of(parent));
        let button = ALL.get(button).copied();
        let (Some(pane), Some(button)) = (pane, button) else {
            return DefSubclassProc(window, message, w, l);
        };
        match message {
            // Windows shows where the window can go when the mouse is there.
            WM_NCHITTEST if button == Button::Most => return LRESULT(HTTRANSPARENT as isize),
            WM_MOUSEMOVE => {
                pane.set_hot(Some(button));
                track(window, TME_LEAVE);
            }
            WM_MOUSELEAVE => pane.set_hot(None),
            WM_LBUTTONDOWN => pane.keyboard.set(false),
            _ => {}
        }
        let done = DefSubclassProc(window, message, w, l);
        match message {
            // The keys are for the content again: the next Space is not to press it once more.
            WM_LBUTTONUP if GetFocus() == window => pane.focus_content(),
            WM_SETFOCUS | WM_KILLFOCUS => pane.redraw_status(),
            _ => {}
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::Info;
    use crate::desk::{Subject, What};
    use crate::look::{DARK, LIGHT};
    use safe_read::facts::{About, Drive, DriveKind, Fact, Space};
    use safe_read::{Card, State, View, Why};

    /// One of those Windows has for contrast.
    const CONTRAST: Look = Look {
        back: Color(0, 0, 0),
        text: Color(255, 255, 255),
        quiet: Color(255, 255, 255),
        dim: Color(255, 255, 0),
        line: Color(255, 255, 255),
        hot: Color(26, 235, 255),
        on_hot: Color(0, 0, 0),
        on: Color(26, 235, 255),
        on_on: Color(0, 0, 0),
        mark: Color(255, 255, 255),
        dark: true,
        contrast: true,
    };

    fn dot(window: HWND, x: i32, y: i32) -> Color {
        // SAFETY: only asks for a dot of the screen.
        unsafe {
            let mut at = POINT { x, y };
            let _ = ClientToScreen(window, &mut at);
            let dc = GetDC(None);
            let is = GetPixel(dc, at.x, at.y).0;
            ReleaseDC(None, dc);
            Color(is as u8, (is >> 8) as u8, (is >> 16) as u8)
        }
    }

    /// For somebody to look at: see `tests/common`.
    fn picture(pane: &Pane, name: &str) {
        let Some(folder) = std::env::var_os("PREVIEW_PICTURES") else {
            return;
        };
        let at = pane.rect();
        let mut lines = format!("P3 {} {} 255\n", at.w, at.h);
        // SAFETY: only asks for what is on the screen.
        unsafe {
            let screen = GetDC(None);
            let dc = CreateCompatibleDC(Some(screen));
            let copy = CreateCompatibleBitmap(screen, at.w, at.h);
            let before = SelectObject(dc, copy.into());
            let _ = BitBlt(dc, 0, 0, at.w, at.h, Some(screen), at.x, at.y, SRCCOPY);
            for y in 0..at.h {
                for x in 0..at.w {
                    let c = GetPixel(dc, x, y).0;
                    lines += &format!("{} {} {}\n", c & 0xFF, c >> 8 & 0xFF, c >> 16 & 0xFF);
                }
            }
            SelectObject(dc, before);
            let _ = DeleteObject(copy.into());
            let _ = DeleteDC(dc);
            ReleaseDC(None, screen);
        }
        let to = std::path::Path::new(&folder).join(format!("{name}.ppm"));
        std::fs::write(to, lines).unwrap();
    }

    #[test]
    #[ignore = "takes the screen"]
    fn it_has_the_colours_it_is_told_and_changes_them_while_it_is_open() {
        // SAFETY: once for the process, and the thread ends with the test.
        unsafe {
            use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
            use windows::Win32::UI::HiDpi::*;
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        register().unwrap();
        let tools = Tools::new().unwrap();
        let screen = system::screen_at((0, 0));
        let pane = Pane::new(1, LIGHT, screen).unwrap();
        pane.prepare(&tools);
        let long = "很长的名字".repeat(12);
        let text = Text {
            name: format!("{long}.tar.jpg.exe"),
            path: format!(r"C:\Users\文件夹\{long}.tar.jpg.exe"),
            notes: vec![
                "已选取 3 个项目，这是第一个".into(),
                "文件已更改，可以重新加载".into(),
            ],
            act: Some("重新加载"),
            full: true,
            reload: true,
            copy: true,
            open: true,
            ..Text::default()
        };
        // As full as can be told by looking.
        let half = Space {
            label: "数据".into(),
            system: "NTFS".into(),
            total: 1 << 40,
            free: 1 << 39,
            available: 1 << 38,
            limited: true,
        };
        let (name, kind, space) = ("D:".into(), DriveKind::Fixed, Fact::Is(half));
        let about = About::Drive(Drive { name, kind, space });
        let view = View {
            choice: 1,
            name: "数据 (D:)".into(),
            state: State::Card(Card::of(Some(Why::NoFile), about)),
            actual: None,
            changed: false,
            gone: false,
        };
        let subject = Subject {
            what: What::Folder,
            path: Some(r"D:\".into()),
            name: "D:".into(),
            title: "数据 (D:)".into(),
            size: None,
            modified: None,
            id: Vec::new(),
        };
        let body = Info::of(&view, &subject).unwrap();
        pane.show(text.clone(), Some(Box::new(body)));
        let size = pane.wanted(screen, &tools);
        pane.put(place::around(screen.work.middle(), size, screen.work));
        pane.appear();
        pane.turn_top();
        for (name, look) in [("light", LIGHT), ("dark", DARK), ("contrast", CONTRAST)] {
            pane.set_look(look);
            // As if somebody had gone to a button with Tab.
            pane.keyboard.set(true);
            let mut message = MSG::default();
            let by = std::time::Instant::now() + std::time::Duration::from_millis(400);
            while std::time::Instant::now() < by {
                // SAFETY: the messages are this thread's.
                unsafe {
                    while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                        DispatchMessageW(&message);
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let layout = pane.layout();
            let window = pane.window.get();
            assert_eq!(dot(window, 3, layout.name.h - 3), look.back, "{name}");
            assert_eq!(dot(window, 3, layout.content.y - 1), look.line, "{name}");
            let top = rect_in(pane.button(Button::Top), window);
            assert_eq!(dot(window, top.x + 3, top.y + 3), look.on, "{name}");
            picture(&pane, name);
        }
        assert_eq!(text_of(pane.window.get()), text.name);
        pane.end();
    }
}
