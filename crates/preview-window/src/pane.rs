//! One window: its frame, its buttons and what is written in them. The content has a window of its own in it, drawn by its
//! [`Body`]; the buttons are Windows' own, so that the keyboard and a screen reader know them.
//!
//! What happens in a window is only written down here ([`Event`]) and done by [`crate::app`] afterwards: Windows calls in the
//! middle of whatever is asked of it.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, Weak};

use lang::tr;
use windows::core::{w, Owned, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemServices::MK_CONTROL;
use windows::Win32::UI::Accessibility::{
    CAccPropServices, IAccPropServices, Name_Property_GUID, PROPID_ACC_NAME,
};
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, GetSystemMetricsForDpi, SystemParametersInfoForDpi,
};
use windows::Win32::UI::Input::Ime::{ImmAssociateContext, HIMC};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::Touch::*;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::body::{Body, Field, Go, Hand, Letters, Lock, Menu, Own, Slide, BESIDE, NOTCH, OWN};
use crate::canvas::{Canvas, Painter, Tools};
use crate::desk::Id;
use crate::keys::Focus;
use crate::look::{Color, Look};
use crate::name::shorten;
use crate::place::{self, units, Layout, Rect, Size};
use crate::reader::Reader;
use crate::system::{self, Screen};

mod ask;
mod bare;
mod film;
mod link;
mod lock;
mod side;
mod slide;

pub(crate) use side::Turn;

pub(crate) const CLASS: PCWSTR = w!("FinalTools.Preview");
const CONTENT: PCWSTR = w!("FinalTools.Preview.Content");

/// In the order Tab goes through them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Button {
    /// Has the secret that is written be seen, and has it open the file.
    Show,
    Unlock,
    /// Beside the line to write in, with this number.
    Beside(u8),
    /// Closes and opens the list beside the content.
    Side,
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
    /// Has the address that is asked about be opened, copies it, and does neither.
    Follow,
    Address,
    Cancel,
}

const ALL: [Button; 17 + OWN + BESIDE] = [
    Button::Show,
    Button::Unlock,
    Button::Beside(0),
    Button::Beside(1),
    Button::Beside(2),
    Button::Beside(3),
    Button::Side,
    Button::Own(0),
    Button::Own(1),
    Button::Own(2),
    Button::Own(3),
    Button::Own(4),
    Button::Own(5),
    Button::Own(6),
    Button::Own(7),
    Button::Own(8),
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
    Button::Follow,
    Button::Address,
    Button::Cancel,
];

pub(crate) enum Event {
    Press(Id, Button),
    /// By Alt+F4, the taskbar, the menu of the window.
    Close(Id),
    /// It was moved or its size changed by the person, or that begins.
    Moving(Id, bool),
    /// It went to the taskbar or came back.
    Least(Id, bool),
    Hand(Id, Hand),
    /// It was pressed beside what is asked, on something that is not the content.
    Outside(Id),
    /// This entry of the list beside the content.
    Pick(Id, usize),
    /// What the person did with this slider of the content.
    Slid(Id, usize, Slide),
    /// Something else is written in the field.
    Written(Id),
    /// A screen reader wants that of a part of the text.
    Go(Id, Range<usize>, Go),
    /// The content was drawn: what is written beside it may be about how.
    Drawn(Id),
    /// The canvas has to be another one.
    Lost,
    Front,
    Screens,
    Look,
    /// Nobody sees or hears any of it now, for this reason, or that is over.
    Away(Away, bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Away {
    Locked,
    /// Somebody else is at this computer, or this one is not seen from afar any more.
    Apart,
    Asleep,
}

thread_local! {
    static EVENTS: RefCell<VecDeque<Event>> = const { RefCell::new(VecDeque::new()) };
    #[cfg(test)]
    pub(crate) static FAIL_CANVASES: Cell<u32> = const { Cell::new(0) };
    /// The window that is told that there are some.
    static HUB: Cell<isize> = const { Cell::new(0) };
}

/// How something is that is switched on and off.
fn is_on(on: bool) -> &'static str {
    if on {
        tr!("开", "On")
    } else {
        tr!("关", "Off")
    }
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
    /// It is the one beside the results: only the content and what belongs to that, and it never has the focus.
    bare: bool,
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
    /// Those of them that are not there because nobody can write here, a bit for each.
    mute: Cell<u32>,
    /// Where the person writes, if the content has something like that, and what is around it.
    edit: Cell<HWND>,
    field: RefCell<Option<Field>>,
    /// The same for a secret, whether that can be read there, and whether there was more of it than may be.
    secret: Cell<HWND>,
    lock: RefCell<Option<Lock>>,
    shows: Cell<bool>,
    over: Cell<bool>,
    /// What is written there was not changed since it was sent.
    sent: Cell<bool>,
    /// What an input method will put its letters in the place of.
    chosen: Cell<(usize, usize)>,
    side: side::Aside,
    asked: ask::Asked,
    leads: link::Leads,
    slides: slide::Slides,
    film: RefCell<Option<film::Film>>,
    /// Where the fingers were last, and how far from each other.
    fingers: Cell<(POINT, u64)>,
    canvas: RefCell<Option<Canvas>>,
    /// The last key or click was a key: only then the focus is marked.
    pub keyboard: Cell<bool>,
    hot: Cell<Option<Button>>,
    down: Cell<bool>,
    /// The mouse is moving it, or changing its size.
    pub moving: Cell<bool>,
    /// On the taskbar only.
    least: Cell<bool>,
    /// As it was put here last, if not by the person.
    put: Cell<Option<Rect>>,
    top: Cell<bool>,
    /// While it fills the screen: how it was before.
    before: Cell<Option<(Rect, WINDOW_STYLE)>>,
    /// Nobody is to see it before it is drawn, though it is shown.
    hides: Cell<bool>,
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
        class(side::SIDE, WNDCLASS_STYLES(0), Some(side::side_procedure))?;
        class(
            slide::SLIDE,
            WNDCLASS_STYLES(0),
            Some(slide::slide_procedure),
        )?;
        class(CONTENT, CS_DBLCLKS, Some(content_procedure))
    }
}

impl Pane {
    /// Makes the window. Nobody sees it yet.
    pub fn new(id: Id, look: Look, screen: Screen) -> windows::core::Result<Rc<Pane>> {
        let bare = id == crate::desk::BESIDE;
        let pane = Rc::new(Pane {
            id,
            bare,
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
            mute: Cell::default(),
            edit: Cell::default(),
            field: RefCell::default(),
            secret: Cell::default(),
            lock: RefCell::default(),
            shows: Cell::default(),
            over: Cell::default(),
            sent: Cell::default(),
            chosen: Cell::default(),
            side: side::Aside::default(),
            asked: ask::Asked::default(),
            leads: link::Leads::default(),
            slides: slide::Slides::default(),
            film: RefCell::default(),
            fingers: Cell::default(),
            canvas: RefCell::default(),
            keyboard: Cell::new(false),
            hot: Cell::default(),
            down: Cell::default(),
            moving: Cell::default(),
            least: Cell::default(),
            put: Cell::default(),
            top: Cell::default(),
            before: Cell::default(),
            hides: Cell::default(),
        });
        // SAFETY: the windows are this thread's. The procedures find what is shared with them until the window is gone, for
        // which they hold a count of it.
        unsafe {
            let module = GetModuleHandleW(None)?;
            let (x, y) = screen.work.middle();
            let (extra, style, size) = if bare {
                (bare::EXTRA, bare::STYLE, bare::SIZE)
            } else {
                (WS_EX_APPWINDOW, STYLE, Size { w: 960, h: 640 })
            };
            let window = CreateWindowExW(
                extra,
                CLASS,
                None,
                style,
                x,
                y,
                units(size.w, screen.dpi),
                units(size.h, screen.dpi),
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
            if bare {
                set(window, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND.0);
            }
            // Not `WS_TABSTOP`: which is next is told here, for some of them come and go.
            let child = |class, style: u32| {
                let style = WINDOW_STYLE(WS_CHILD.0 | WS_CLIPSIBLINGS.0 | style);
                let zero = CW_USEDEFAULT;
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    class,
                    w!(""),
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
                let made = child(w!("BUTTON"), BS_OWNERDRAW as u32)?;
                let _ = SetWindowSubclass(made, Some(button_procedure), n, 0);
                pane.buttons.borrow_mut().push((button, made));
            }
            let content = child(CONTENT, WS_VISIBLE.0)?;
            pane.content.set(content);
            let _ = pane.reader.set(Reader::new(id, content));
            pane.edit.set(child(w!("EDIT"), ES_AUTOHSCROLL as u32)?);
            let read = (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32;
            let fields = [child(w!("EDIT"), read)?, child(w!("EDIT"), read)?];
            for field in fields {
                let _ = ImmAssociateContext(field, HIMC::default());
            }
            pane.asked.fields.set(fields);
            pane.call_asked();
            if bare {
                for field in [pane.edit.get(), fields[0], fields[1]] {
                    let _ = SetWindowSubclass(field, Some(bare::field_procedure), 0, 0);
                }
            }
            pane.side.window.set(child(side::SIDE, 0)?);
            pane.slides
                .windows
                .set([child(slide::SLIDE, 0)?, child(slide::SLIDE, 0)?]);
            let [first, second] = pane.slides.windows.get();
            // No key is for an input method where nothing is written.
            for window in [content, pane.side.window.get(), first, second] {
                let _ = ImmAssociateContext(window, HIMC::default());
            }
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

    /// The names of the two fields a link is asked about in.
    fn call_asked(&self) {
        let [to, says] = self.asked.fields.get();
        let _ = call_it(to, tr!("网址", "Link address"));
        let _ = call_it(says, tr!("网址的说明", "About this link"));
    }

    /// Whatever is written around the content is in another language from now on.
    pub fn reword(&self) {
        self.call_asked();
        self.reword_asked();
        if let Some(lock) = self.lock.borrow().as_ref() {
            let _ = call_it(self.secret.get(), lock.name);
        }
        if let Some(field) = self.field.borrow().as_ref() {
            let _ = call_it(self.edit.get(), field.name);
        }
        self.label();
        self.name_content();
        self.arrange();
        self.redraw();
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
        self.end_lock();
        self.end_side();
        self.end_slides();
        self.film.take();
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
        let fonts = fonts(dpi);
        if let Some(fonts) = &fonts {
            // They have another font before the one there is now is let go of.
            let [to, says] = self.asked.fields.get();
            for field in [self.edit.get(), self.secret.get(), to, says] {
                dress_field(field, fonts);
            }
        }
        *self.fonts.borrow_mut() = fonts;
        self.dress_asked();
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

    /// Has the content find out what can only be told by measuring.
    pub fn measure(&self) {
        let look = self.look.get();
        if let (Some(body), Some(canvas)) = (
            self.body.borrow_mut().as_mut(),
            self.canvas.borrow().as_ref(),
        ) {
            body.measure(&canvas.painter(&look));
        }
    }

    pub fn with_body<T>(&self, how: impl FnOnce(&mut dyn Body) -> T) -> Option<T> {
        let mut body = self.body.borrow_mut();
        body.as_mut().map(|b| how(b.as_mut()))
    }

    /// The whole of what is seen, from one moment to the next.
    pub fn show(&self, mut text: Text, body: Option<Box<dyn Body>>) {
        // Nothing of the one before is asked about any more, nor is it said where it led.
        let was_asking = body.is_some() && self.is_asking();
        let was_locked = body.is_some() && self.is_locked();
        if let Some(body) = body {
            // Whatever was written there was for the one before.
            self.end_lock();
            if was_asking {
                let is_here = self.focus().is_some();
                self.set_asked(None);
                if is_here {
                    self.focus_content();
                }
            }
            self.reset_side();
            *self.body.borrow_mut() = Some(body);
            // Not when it is drawn next: one on the taskbar is not.
            self.renew_film();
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
        let is_other = was_locked || was_asking;
        if is_other {
            self.label();
        }
        if changed || is_other {
            self.arrange();
            self.redraw();
        } else {
            self.redraw_content();
        }
    }

    /// The buttons the content has of its own, what is written beside them and what it says of itself, as they are now. Whether
    /// more is to be drawn for that than one line.
    pub fn renew(&self) -> bool {
        let own = self.with_body(|body| {
            let own = (body.buttons(), body.line());
            // What is written goes to whoever has the focus.
            let field = (!self.bare).then(|| body.field()).flatten();
            let is_mute = |n: &usize| self.bare && body.writes_for(*n);
            let mute = (0..OWN).filter(is_mute).map(|n| 1 << n).sum();
            (own, body.notes(), field, mute)
        });
        let (own, notes, field, mute) = own.unwrap_or_default();
        let is_mute = self.mute.replace(mute) != mute;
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
        let changed = now.0 != before.0 || is_mute;
        drop(now);
        let before = std::mem::replace(&mut *self.field.borrow_mut(), field);
        let field = self.field.borrow();
        if before.as_ref().map(|f| &f.says) != field.as_ref().map(|f| &f.says) {
            self.redraw_part(self.layout().field);
        }
        let of = |field: &Option<Field>| field.as_ref().map(|f| f.buttons.clone());
        let is_field = of(&before) != of(&field);
        drop(field);
        let (is_aside, is_lock) = (self.renew_side(), self.renew_lock());
        let is_slid = self.renew_slides();
        let changed = changed || had != self.has_own() || is_noted || is_field;
        let changed = changed || is_aside || is_lock || is_slid;
        if is_field {
            self.name_content();
        }
        if changed {
            self.label();
            self.arrange();
            self.redraw();
        }
        if is_lock {
            self.show_lock();
        }
        changed
    }

    fn has_own(&self) -> bool {
        let own = self.own.borrow();
        let is_said = self.bare && self.message.borrow().is_some();
        !own.0.is_empty() || !own.1.is_empty() || is_said || self.has_side()
    }

    /// Whether this one of the content's own buttons is there.
    fn has_button(&self, n: usize) -> bool {
        n < self.own.borrow().0.len() && self.mute.get() & 1 << n == 0
    }

    /// How many of them there are, with the one for the list beside it, and how wide each is.
    fn own_buttons(&self, layout: &Layout) -> (i32, i32) {
        let count = (0..OWN).filter(|n| self.has_button(*n)).count();
        let (count, dpi) = (count as i32 + i32::from(self.has_side()), self.dpi.get());
        let width = if self.bare {
            place::own(layout.own.w, count, dpi)
        } else {
            units(place::OWN, dpi)
        };
        (count, width)
    }

    /// Where it is written what the content says beside its buttons.
    fn line_of_own(&self, layout: &Layout) -> Rect {
        let (gap, dpi) = (units(12, self.dpi.get()), self.dpi.get());
        let (buttons, wide) = self.own_buttons(layout);
        let mut taken = buttons * wide + units(4, dpi);
        if layout.slide.h > 0 {
            taken -= wide;
            if self.slides.now.borrow().len() > 1 {
                taken += units(place::SHORT + 4, dpi);
            }
        }
        Rect {
            x: gap,
            w: (layout.own.w - 2 * gap - taken).max(0),
            ..layout.own
        }
    }

    /// What the content is called for who does not see it: all that is written there.
    pub fn name_content(&self) {
        let says = {
            let body = self.body.borrow();
            self.named(body.as_ref().map(|b| b.says()).unwrap_or_default())
        };
        // Who reads the window aloud hears of each new name.
        title(self.content.get(), &says);
    }

    fn named(&self, mut says: String) -> String {
        let text = self.text.borrow();
        if !says.contains(&text.name) {
            says = safe_read::sentences(&text.name, &says);
        }
        for note in &text.notes {
            says = safe_read::sentences(&says, note);
        }
        if text.pinned {
            says = safe_read::sentences(&says, tr!("已固定", "Pinned"));
        }
        says
    }

    /// In place of where the file is, until it is something else or None.
    pub fn say(&self, message: Option<String>) {
        if *self.message.borrow() != message {
            let had = self.has_own();
            *self.message.borrow_mut() = message;
            if had != self.has_own() {
                self.arrange();
                self.redraw();
            }
            self.redraw_status();
            self.tell_link();
        }
    }

    fn redraw_status(&self) {
        let layout = self.layout();
        self.redraw_part(if self.bare { layout.own } else { layout.status });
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
        let beside = self
            .field
            .borrow()
            .as_ref()
            .map(|field| field.buttons.len());
        title(self.window.get(), &text.name);
        // SAFETY: the windows are this thread's.
        let focus = unsafe { GetFocus() };
        self.show_field(beside.is_some(), focus);
        for (button, window) in self.buttons.borrow().iter().copied() {
            let there = match button {
                Button::Show | Button::Unlock => self.is_locked(),
                Button::Follow => self.can_follow(),
                Button::Address | Button::Cancel => self.is_asking(),
                Button::Side => self.has_side(),
                Button::Own(n) => self.has_button(n.into()),
                Button::Beside(n) => beside.is_some_and(|count| usize::from(n) < count),
                Button::Act => text.act.is_some(),
                // The rest is of a window that somebody opened.
                _ if self.bare => false,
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

    fn show_field(&self, there: bool, focus: HWND) {
        let edit = self.edit.get();
        // SAFETY: the windows are this thread's.
        unsafe {
            if there == (GetWindowLongPtrW(edit, GWL_STYLE) as u32 & WS_VISIBLE.0 != 0) {
                return;
            }
            if there {
                let field = self.field.borrow();
                let _ = call_it(edit, field.as_ref().map_or("", |field| field.name));
                title(edit, field.as_ref().map_or("", |field| &field.text));
            } else {
                if focus == edit {
                    self.focus_content();
                }
                // Nothing of it is left there.
                title(edit, "");
            }
            let _ = ShowWindow(edit, if there { SW_SHOWNA } else { SW_HIDE });
        }
    }

    /// What is written in the field.
    pub fn written(&self) -> String {
        text_of(self.edit.get())
    }

    /// Only so much of it was taken.
    pub fn write(&self, text: &str) {
        let edit = self.edit.get();
        title(edit, text);
        let end = text.encode_utf16().count();
        // SAFETY: the window is this thread's.
        unsafe {
            SendMessageW(
                edit,
                EM_SETSEL,
                Some(WPARAM(end)),
                Some(LPARAM(end as isize)),
            )
        };
    }

    /// Whatever is written there is replaced by what is written next.
    pub fn focus_field(&self) {
        let field = [self.edit.get(), self.secret.get()];
        let edit = field[usize::from(self.is_locked())];
        self.give_focus(edit);
        // SAFETY: the window is this thread's.
        unsafe { SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1))) };
    }

    /// To a part of this window. The one beside the results never takes it from where the person writes.
    fn give_focus(&self, to: HWND) {
        if !self.bare {
            // SAFETY: the window is this thread's.
            let _ = unsafe { SetFocus(Some(to)) };
        }
    }

    /// The frame around the line to write in, that line, and where it is said what came of it.
    fn parts_of_field(&self, at: Rect) -> [Rect; 3] {
        let dpi = self.dpi.get();
        let gap = units(12, dpi);
        let beside = self.field.borrow().as_ref().map_or(0, |f| f.buttons.len()) as i32;
        let right = at.w - units(4, dpi) - beside * units(place::OWN, dpi) - gap;
        // As wide as the longest there is, so that nothing moves with what is found.
        let says = units(118, dpi).min((right - gap) / 2).max(0);
        let h = units(28, dpi).min(at.h);
        let frame = Rect {
            x: gap,
            y: at.y + (at.h - h) / 2,
            w: (right - says - 2 * gap).max(0),
            h,
        };
        let fonts = self.fonts.borrow();
        let high = fonts.as_ref().map_or(h, |fonts| height(*fonts.text)).min(h);
        let sign = units(30, dpi);
        let edit = Rect {
            x: frame.x + sign,
            y: frame.y + (h - high) / 2,
            w: (frame.w - sign - units(6, dpi)).max(0),
            h: high,
        };
        let says = Rect {
            x: right - says,
            w: says,
            ..at
        };
        [frame, edit, says]
    }

    /// What a button does, how it is now, and its key, if keys come here.
    fn name_of(&self, button: Button) -> String {
        let name = self.name_with_key(button);
        if self.bare {
            bare::without_keys(&name)
        } else {
            name
        }
    }

    fn name_with_key(&self, button: Button) -> String {
        let text = self.text.borrow();
        let full = self.before.get().is_some();
        // SAFETY: only asks.
        let most = unsafe { IsZoomed(self.window.get()) }.as_bool();
        let (own, field) = (self.own.borrow(), self.field.borrow());
        let name = match button {
            Button::Show | Button::Unlock => return self.name_of_lock(button),
            Button::Side => return self.name_of_side(),
            Button::Own(n) => own.0.get(usize::from(n)).map_or("", |own| &own.name),
            Button::Beside(n) => beside(&field, n).map_or("", |own| &own.name),
            Button::Act => text.act.unwrap_or_default(),
            Button::Pin if text.full => tr!(
                "固定：已达 6 个上限，请先关闭一个",
                "Pin: 6 previews are already pinned. Close one first"
            ),
            Button::Pin => tr!(
                "固定：保留这个窗口，之后不能取消，只能关闭",
                "Pin: Keep this window. It can’t be unpinned, only closed"
            ),
            Button::Top if self.top.get() => tr!("置顶：已开启", "Always on Top: On"),
            Button::Top => tr!("置顶：已关闭", "Always on Top: Off"),
            Button::Full if full => tr!("退出全屏（F11 或 Esc）", "Exit Full Screen (F11 or Esc)"),
            Button::Full => tr!("全屏（F11）", "Full Screen (F11)"),
            Button::Reload => tr!("重新加载（F5）", "Reload (F5)"),
            Button::Copy => tr!("复制路径", "Copy Path"),
            Button::Open => tr!("打开（Enter）", "Open (Enter)"),
            Button::With => tr!("打开方式", "Open With…"),
            Button::Least => tr!("最小化", "Minimize"),
            Button::Most if most => tr!("还原", "Restore"),
            Button::Most => tr!("最大化", "Maximize"),
            Button::Close => tr!("关闭（Esc）", "Close (Esc)"),
            // Another one opens the file.
            Button::Follow => tr!("打开这个网址", "Open This Link"),
            Button::Address => tr!("复制网址", "Copy Link"),
            Button::Cancel if self.can_follow() => tr!("取消（Esc）", "Cancel (Esc)"),
            Button::Cancel => tr!("关闭说明（Esc）", "Close Details (Esc)"),
        };
        name.into()
    }

    fn layout(&self) -> Layout {
        let (mut layout, dpi) = (self.layout_without(), self.dpi.get());
        let is_beside = |width| layout.beside(width, dpi);
        if !self.side_width().is_some_and(is_beside) {
            if let Some(width) = self.called_width() {
                layout.call(width, dpi);
            }
        }
        if self.is_locked() {
            layout.lock(dpi);
        }
        if self.is_asking() {
            let [to, says] = self.high_of_asked(layout.name.w);
            layout.ask(to, says, dpi);
        }
        layout
    }

    /// How large the window is without its frame.
    fn inside(&self) -> Size {
        let mut inside = RECT::default();
        // SAFETY: the window is this thread's.
        let _ = unsafe { GetClientRect(self.window.get(), &mut inside) };
        system::rect(inside).size()
    }

    /// As if nothing were beside the content or below it.
    fn layout_without(&self) -> Layout {
        let (inside, text) = (self.inside(), self.text.borrow());
        let (notes, act, dpi) = (text.notes.len() as i32, text.act.is_some(), self.dpi.get());
        let mut layout = if self.bare {
            place::bare(inside, notes, act, self.has_own(), dpi)
        } else {
            let field = self.field.borrow().is_some();
            place::layout(inside, notes, act, self.has_own(), field, dpi)
        };
        if self.has_slides() {
            layout.slide(self.dpi.get());
        }
        layout
    }

    /// Everything in its place.
    fn arrange(&self) {
        self.recall_side();
        let (layout, dpi) = (self.layout(), self.dpi.get());
        let (size, gap) = (units(place::BUTTON, dpi), units(4, dpi));
        let most = self.before.get().is_none();
        let mut right = layout.name.w;
        let mut left = gap;
        let (_, own) = self.own_buttons(&layout);
        let mut own_right = layout.own.w - gap;
        let mut beside = own_right;
        for (button, window) in self.buttons.borrow().iter().rev().copied() {
            // SAFETY: the windows are this thread's.
            let there = unsafe { GetWindowLongPtrW(window, GWL_STYLE) } as u32 & WS_VISIBLE.0 != 0;
            if !there {
                continue;
            }
            let is_covered = match button {
                Button::Own(_) | Button::Side => layout.own.h == 0,
                Button::Beside(_) => layout.field.h == 0,
                _ => false,
            };
            if is_covered {
                put(window, Rect::default());
                continue;
            }
            let at = match button {
                Button::Own(0) if layout.slide.h > 0 => Rect {
                    x: gap,
                    y: layout.slide.y + (layout.slide.h - own) / 2,
                    w: own,
                    h: own,
                },
                Button::Own(_) | Button::Side => {
                    own_right -= own;
                    Rect {
                        x: own_right,
                        y: layout.own.y + (layout.own.h - own) / 2,
                        w: own,
                        h: own,
                    }
                }
                Button::Beside(_) => {
                    beside -= own;
                    Rect {
                        x: beside,
                        y: layout.field.y + (layout.field.h - own) / 2,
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
                    // Beside the results there may be less room than for that.
                    let room = (layout.notes.w - gap * 2).max(0);
                    let w = (self.width(&label) + units(24, dpi)).min(room);
                    let h = units(32, dpi).min(layout.notes.h);
                    Rect {
                        x: room - w,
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
                Button::Close
                    | Button::Most
                    | Button::Least
                    | Button::Act
                    | Button::Own(_)
                    | Button::Beside(_)
                    | Button::Side
                    | Button::Show
                    | Button::Unlock
                    | Button::Follow
                    | Button::Address
                    | Button::Cancel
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
        if layout.field.h > 0 {
            let [_, edit, _] = self.parts_of_field(layout.field);
            put(self.edit.get(), edit);
        } else {
            put(self.edit.get(), Rect::default());
        }
        if self.is_asking() {
            self.put_asked(&layout);
        }
        if self.is_locked() {
            let parts = self.parts_of_lock(&layout);
            put(self.secret.get(), parts.line);
            put(self.button(Button::Show), parts.show);
            put(self.button(Button::Unlock), parts.open);
        }
        if self.put_side(layout.side) {
            let button = self.button(Button::Side);
            title(button, &self.name_of(Button::Side));
            // SAFETY: the window is this thread's.
            let _ = unsafe { InvalidateRect(Some(button), None, false) };
        }
        if layout.slide.h > 0 {
            self.put_slides(&layout, own_right - gap);
        } else {
            // Not over what took their place.
            for slider in self.slides.windows.get() {
                put(slider, Rect::default());
            }
        }
        put(self.content.get(), layout.content);
        self.tell_tip();
        self.tell_link();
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
        if self.has_side_focus() {
            return Some(Focus::Side);
        }
        if self.focused_slide().is_some() {
            return Some(Focus::Slider);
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

    /// The content, or where the secret is written without which there is none. While something is asked it is the button that
    /// opens nothing.
    pub fn focus_content(&self) {
        let to = if self.is_asking() {
            self.button(Button::Cancel)
        } else if self.is_locked() {
            self.secret.get()
        } else {
            self.content.get()
        };
        self.give_focus(to);
    }

    /// From the content through all the buttons there are and back.
    pub fn focus_next(&self, back: bool) {
        self.keyboard.set(true);
        let all = self.buttons.borrow().clone();
        // SAFETY: the windows are this thread's.
        unsafe {
            // A slider comes after the first button, as it is seen.
            let mut there: Vec<HWND> = all.iter().map(|(_, h)| *h).collect();
            let after = all.iter().position(|(b, _)| *b == Button::Own(0));
            let after = after.map_or(0, |n| n + 1);
            there.splice(after..after, self.slides.windows.get());
            let there = there
                .into_iter()
                .filter(|h| IsWindowVisible(*h).as_bool() && IsWindowEnabled(*h).as_bool());
            let fields = [self.side.window.get(), self.edit.get(), self.secret.get()];
            let fields = fields.into_iter().filter(|h| IsWindowVisible(*h).as_bool());
            let ring = [self.content.get()].into_iter().chain(fields).chain(there);
            let ring: Vec<HWND> = if self.is_asking() {
                let asked = self.ring_of_asked().into_iter();
                asked.filter(|h| IsWindowVisible(*h).as_bool()).collect()
            } else {
                ring.collect()
            };
            if ring.is_empty() {
                return;
            }
            let at = ring.iter().position(|h| *h == GetFocus()).unwrap_or(0);
            let step = if back { ring.len() - 1 } else { 1 };
            self.give_focus(ring[(at + step) % ring.len()]);
        }
        self.redraw_content();
        self.redraw_status();
    }

    // ---- size and place ----

    /// How large it has to be for the content there is, when it has not been so large before.
    pub fn wanted(&self, screen: Screen) -> Size {
        let (work, dpi) = (screen.work, screen.dpi);
        let text = self.text.borrow();
        let around = self.frame(dpi);
        let (notes, act) = (text.notes.len() as i32, text.act.is_some());
        let slides = if self.has_slides() {
            place::slide(dpi)
        } else {
            0
        };
        let chrome = place::chrome(notes, act, self.has_own(), dpi) + slides;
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
        let little = self
            .canvas
            .borrow()
            .as_ref()
            .and_then(|canvas| body.height(&canvas.painter(&look), CARD as f32));
        match little {
            Some(height) => {
                let size = Size {
                    w: units(CARD, dpi) + around.w,
                    h: (units(height.ceil() as i32, dpi) + around.h).max(units(CARD_HIGH, dpi)),
                };
                place::plain(size, work, dpi)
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
        let theirs = self.put.get().is_some_and(|put| put != self.rect());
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
        self.put.set(Some(self.rect()));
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
            self.put.set(Some(Rect::default()));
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
            self.put.set(Some(Rect::default()));
        }
    }

    pub fn is_least(&self) -> bool {
        self.least.get()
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
            let at = if let Some((at, frame)) = self.before.take() {
                SetWindowLongPtrW(window, GWL_STYLE, (style | frame).0 as isize);
                at
            } else {
                let at = self.rect();
                self.before.set(Some((at, WINDOW_STYLE(style.0 & FRAME.0))));
                let bare = WINDOW_STYLE(style.0 & !FRAME.0);
                SetWindowLongPtrW(window, GWL_STYLE, bare.0 as isize);
                self.screen().all
            };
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

    /// Release the old swap chain before creating another for the same window.
    pub fn prepare(&self, tools: &Rc<Tools>) -> windows::core::Result<()> {
        self.lose_side();
        self.canvas.take();
        #[cfg(test)]
        if FAIL_CANVASES.get() > 0 {
            FAIL_CANVASES.set(FAIL_CANVASES.get() - 1);
            return Err(E_FAIL.into());
        }
        let canvas = Canvas::new(tools.clone(), self.content.get())?;
        self.canvas.replace(Some(canvas));
        Ok(())
    }

    fn draw_content(&self) {
        self.renew_film();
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
            if !focused {
                return;
            }
            // A little around it, so that nothing of it is covered.
            let held = body.held().map_or(Vec::new(), |held| held.areas);
            for at in &held {
                let at = crate::body::Area {
                    x: at.x - 3.0,
                    y: at.y - 1.0,
                    w: at.w + 6.0,
                    h: at.h + 2.0,
                };
                mark(to, at, look.mark);
            }
            if held.is_empty() {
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
            let script = body.script();
            let name = script.as_ref().map(|_| self.named(body.says()));
            reader.read(script, name.unwrap_or_default());
        }
        let is_other = body.due().is_some() || body.line() != self.own.borrow().1;
        if is_other {
            told(Event::Drawn(self.id));
        }
        self.look_under();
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
            h: layout.field.y,
            ..layout.name
        };
        // Beside the results the name is seen in these.
        let name = |dc| {
            let mut x = gap;
            if text.pinned {
                let sign = Rect {
                    x,
                    w: units(20, dpi),
                    ..layout.name
                };
                write(dc, "\u{E840}", sign, *fonts.signs, look.text);
                x += units(24, dpi);
                let says = tr!("已固定", "Pinned");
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
        };
        paint(to, above, look.back, |dc| {
            if !self.bare {
                name(dc);
            }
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
            if layout.field.h == 0 {
                line(dc, layout.content.y - 1, layout.name.w, look.line);
            }
        });
        paint(to, layout.field, look.back, |dc| {
            let [edge, _, says] = self.parts_of_field(layout.field);
            // SAFETY: only asks.
            let has_focus = unsafe { GetFocus() } == self.edit.get();
            let (thick, with) = if has_focus {
                (units(2, dpi), look.mark)
            } else {
                (1, look.quiet)
            };
            frame(dc, edge, thick, with);
            let sign = Rect {
                w: units(30, dpi),
                ..edge
            };
            let field = self.field.borrow();
            let shown = field.as_ref().map_or("", |field| field.sign);
            write_in_the_middle(dc, shown, sign, *fonts.signs, look.quiet);
            let what = field.as_ref().map_or("", |field| &field.says);
            let what = measured(*fonts.text, |width| shorten(what, says.w, width));
            write(dc, &what, says, *fonts.text, look.text);
            line(dc, layout.content.y - 1, layout.field.w, look.line);
        });
        self.draw_lock(to, &layout);
        self.draw_asked(to, &layout);
        paint(to, layout.slide, look.back, |dc| {
            line(dc, layout.slide.y, layout.slide.w, look.line);
        });
        paint(to, layout.own, look.back, |dc| {
            if layout.slide.h == 0 {
                line(dc, layout.own.y, layout.own.w, look.line);
            }
            let at = self.line_of_own(&layout);
            // There is no other line where the window has only the content.
            let (own, message) = (self.own.borrow(), self.message.borrow());
            let link = self.link().filter(|_| self.bare);
            let other = message.as_ref().filter(|_| self.bare).or(link.as_ref());
            let says = other.unwrap_or(&own.1);
            let says = measured(*fonts.text, |width| shorten(says, at.w, width));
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
            let link = self.link();
            let hint = match self.focused_button() {
                Some(button) if self.keyboard.get() => Some(self.name_of(button)),
                _ => self.hint_of_slide().filter(|_| self.keyboard.get()),
            };
            let (says, with) = match (message.as_ref(), link.as_ref().or(hint.as_ref())) {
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
            Button::Side => self.is_side_open(),
            Button::Show => self.shows_secret(),
            Button::Own(n) => {
                let own = self.own.borrow();
                own.0.get(usize::from(n)).is_some_and(|own| own.on)
            }
            Button::Beside(n) => beside(&self.field.borrow(), n).is_some_and(|own| own.on),
            _ => false,
        };
        let dim = button == Button::Pin && text.full;
        let (back, with) = match (on, hot) {
            (true, _) => (look.on, look.on_on),
            (_, true) => (look.hot, look.on_hot),
            _ => (look.back, if dim { look.dim } else { look.text }),
        };
        paint(item.hDC, at, back, |dc| {
            if button == Button::Act || button.is_asked() {
                if !hot {
                    frame(dc, at, 1, look.quiet);
                }
                let label = match button {
                    Button::Act => text.act.unwrap_or_default(),
                    _ => self.label_of(button),
                };
                write_in_the_middle(dc, label, at, *fonts.text, with);
            } else {
                let sign = self.sign(button);
                let font = match button {
                    // Those of the font are in the part for private use.
                    Button::Own(_) | Button::Beside(_) if sign.is_ascii() => *fonts.text,
                    Button::Least | Button::Most | Button::Close => *fonts.small,
                    _ => *fonts.signs,
                };
                write_in_the_middle(dc, sign, at, font, with);
            }
            // Of what is asked it is always seen which one Enter is.
            let is_marked = self.keyboard.get() || button.is_asked();
            if item.itemState.0 & ODS_FOCUS.0 != 0 && is_marked {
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
            Button::Beside(n) => beside(&self.field.borrow(), n).map_or("", |own| own.sign),
            Button::Act => "",
            Button::Show => "\u{E7B3}",
            Button::Unlock => "\u{E72A}",
            Button::Side => "\u{E8A0}",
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
            // These are in words.
            Button::Follow | Button::Address | Button::Cancel => "",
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
            let mut text = [0];
            let followed = followed(window, &mut text);
            let tools = self.tools().into_iter();
            for tool in tools
                .map(|tool| info(window, tool, &mut text))
                .chain([followed])
            {
                SendMessageW(
                    tip,
                    TTM_ADDTOOLW,
                    None,
                    Some(LPARAM(&raw const tool as isize)),
                );
            }
        }
    }

    /// Has that be written there on the screen, or nowhere any more.
    fn follow_tip(&self, what: Option<(POINT, String)>) {
        let (window, tip) = (self.window.get(), self.tip.get());
        let (at, text) = what.clone().unwrap_or_default();
        let mut text: Vec<u16> = text.encode_utf16().chain([0]).collect();
        let told = followed(window, &mut text);
        let told = Some(LPARAM(&raw const told as isize));
        // SAFETY: the structure and the text in it outlive the calls, which copy them.
        unsafe {
            if what.is_some() {
                SendMessageW(tip, TTM_UPDATETIPTEXTW, None, told);
                let at = (at.x as u16 as u32 | (at.y as u16 as u32) << 16) as isize;
                SendMessageW(tip, TTM_TRACKPOSITION, None, Some(LPARAM(at)));
            }
            let is = WPARAM(what.is_some().into());
            SendMessageW(tip, TTM_TRACKACTIVATE, Some(is), told);
        }
    }

    /// How high what is written there is on the screen.
    fn high_of_tip(&self) -> i32 {
        let mut text = [0];
        let told = followed(self.window.get(), &mut text);
        let told = Some(LPARAM(&raw const told as isize));
        // SAFETY: the structure outlives the call.
        let size = unsafe { SendMessageW(self.tip.get(), TTM_GETBUBBLESIZE, None, told) };
        (size.0 as u32 >> 16) as i32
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
        if self.bare {
            if let Some(heard) = self.hear_bare(message, w, l) {
                return heard;
            }
        }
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
            WM_COMMAND if l.0 == self.edit.get().0 as isize => {
                match (w.0 >> 16) as u32 {
                    EN_CHANGE => told(Event::Written(self.id)),
                    EN_SETFOCUS | EN_KILLFOCUS => {
                        self.redraw_part(self.layout().field);
                        self.redraw_status();
                    }
                    _ => {}
                }
                DONE
            }
            WM_COMMAND if self.is_locked() && l.0 == self.secret.get().0 as isize => {
                match (w.0 >> 16) as u32 {
                    // While its memory is written over nobody wrote anything.
                    EN_CHANGE if !lock::is_own() => {
                        self.is_written();
                        told(Event::Written(self.id));
                    }
                    EN_MAXTEXT => {
                        if let Some(says) = self.is_over() {
                            self.announce(&says);
                        }
                    }
                    EN_SETFOCUS | EN_KILLFOCUS => {
                        self.redraw_lock();
                        self.redraw_status();
                    }
                    _ => {}
                }
                DONE
            }
            WM_COMMAND if self.asked.fields.get().iter().any(|f| f.0 as isize == l.0) => {
                if [EN_SETFOCUS, EN_KILLFOCUS].contains(&((w.0 >> 16) as u32)) {
                    self.redraw_asked();
                    self.redraw_status();
                }
                DONE
            }
            WM_LBUTTONDOWN if self.is_beside_asked(point(l)) => {
                told(Event::Outside(self.id));
                DONE
            }
            WM_NCLBUTTONDOWN if self.is_asking() && w.0 as u32 == HTCAPTION => {
                told(Event::Outside(self.id));
                None
            }
            // The latter is for one that nobody can write in.
            WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
                let look = self.look.get();
                let dc = HDC(w.0 as _);
                // SAFETY: the context is that of the line to write in, for as long as it is drawn.
                let brush = unsafe {
                    SetTextColor(dc, reference(look.text));
                    SetBkColor(dc, reference(look.back));
                    SetDCBrushColor(dc, reference(look.back));
                    GetStockObject(DC_BRUSH)
                };
                Some(LRESULT(brush.0 as isize))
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
                let least = w.0 as u32 == SIZE_MINIMIZED;
                if self.least.replace(least) != least {
                    told(Event::Least(self.id, least));
                }
                if !least {
                    title(self.button(Button::Most), &self.name_of(Button::Most));
                    if self.bare {
                        // Its list has a button only if there is room for that.
                        self.label();
                    }
                    self.arrange();
                    self.redraw();
                }
                DONE
            }
            WM_MOVE => {
                self.tell_link();
                None
            }
            WM_ENTERSIZEMOVE | WM_EXITSIZEMOVE => {
                self.moving.set(message == WM_ENTERSIZEMOVE);
                self.tell_link();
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
        if self.wheel_side(w, l) {
            return;
        }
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

    /// What a screen reader asks of the text it has, if that is the one that is seen.
    fn of_text<T>(
        &self,
        letters: &Weak<dyn Letters>,
        how: impl FnOnce(&dyn Body, &Painter) -> T,
    ) -> Option<T> {
        let (body, canvas) = (self.body.try_borrow().ok()?, self.canvas.try_borrow().ok()?);
        let (body, canvas) = (body.as_ref()?, canvas.as_ref()?);
        let now = Arc::downgrade(&body.script()?.letters);
        now.ptr_eq(letters)
            .then(|| how(body.as_ref(), &canvas.painter(&self.look.get())))
    }

    /// The place in the text that is nearest to that point of the content.
    pub fn text_at(&self, letters: &Weak<dyn Letters>, at: POINT) -> Option<usize> {
        let at = self.in_units(at);
        self.of_text(letters, |body, to| body.at(to, at)).flatten()
    }

    /// Where in the content that part of the text is seen.
    pub fn text_places(&self, letters: &Weak<dyn Letters>, part: Range<usize>) -> Vec<RECT> {
        let mut inside = RECT::default();
        // SAFETY: the window is this thread's.
        let _ = unsafe { GetClientRect(self.content.get(), &mut inside) };
        let dot = |n: f32| (n * self.dpi.get() as f32 / 96.0).round() as i32;
        let places = self.of_text(letters, |body, to| body.places(to, part));
        let places = places.unwrap_or_default().into_iter().map(|at| RECT {
            left: dot(at.x).max(0),
            top: dot(at.y).max(0),
            right: dot(at.x + at.w).min(inside.right),
            bottom: dot(at.y + at.h).min(inside.bottom),
        });
        places
            .filter(|at| at.left < at.right && at.top < at.bottom)
            .collect()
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

/// What is written wherever it is wanted ([`Pane::follow_tip`]).
fn followed(window: HWND, text: &mut [u16]) -> TTTOOLINFOW {
    TTTOOLINFOW {
        uFlags: TTF_TRACK | TTF_ABSOLUTE,
        uId: 2,
        ..info(window, None, text)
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

/// Has what is written in it be in the font of the window.
fn dress_field(field: HWND, fonts: &Fonts) {
    let font = WPARAM(fonts.text.0 as usize);
    // SAFETY: the window is this thread's, if there is one, and is told of another font before this one is let go of.
    unsafe { SendMessageW(field, WM_SETFONT, Some(font), Some(LPARAM(1))) };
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

fn height(font: HFONT) -> i32 {
    // SAFETY: the context is as it was in the end, and let go of.
    unsafe {
        let dc = GetDC(None);
        let before = SelectObject(dc, font.into());
        let mut about = TEXTMETRICW::default();
        let _ = GetTextMetricsW(dc, &mut about);
        SelectObject(dc, before);
        ReleaseDC(None, dc);
        about.tmHeight
    }
}

fn beside(field: &Option<Field>, n: u8) -> Option<&Own> {
    field.as_ref()?.buttons.get(usize::from(n))
}

/// Gives a window that has no other name one for who does not see it.
fn call_it(window: HWND, name: &str) -> windows::core::Result<()> {
    let name = HSTRING::from(name);
    // SAFETY: the name outlives the calls. It is Windows' until the window is gone, or has another.
    unsafe {
        let names: IAccPropServices =
            CoCreateInstance(&CAccPropServices, None, CLSCTX_INPROC_SERVER)?;
        for what in [PROPID_ACC_NAME, Name_Property_GUID] {
            names.SetHwndPropStr(window, OBJID_CLIENT.0 as u32, CHILDID_SELF, what, &name)?;
        }
    }
    Ok(())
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

fn reference(Color(r, g, b): Color) -> COLORREF {
    COLORREF(u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16)
}

fn fill(dc: HDC, at: RECT, with: Color) {
    let color = reference(with);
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

fn write_so(dc: HDC, text: &str, at: Rect, font: HFONT, with: Color, how: DRAW_TEXT_FORMAT) {
    if text.is_empty() {
        return;
    }
    let mut text: Vec<u16> = text.encode_utf16().collect();
    let how = how | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX;
    // SAFETY: the context has the font only as long as this.
    unsafe {
        let before = SelectObject(dc, font.into());
        SetTextColor(dc, reference(with));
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

/// The one that has this content, if it is still there. Only on its thread.
pub(crate) fn with_content(content: HWND) -> Option<Rc<Pane>> {
    // SAFETY: only asks. Whatever has a content of ours is of `CLASS`.
    unsafe { of(GetParent(content).ok()?) }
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
                pane.give_focus(window);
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
            WM_MOUSEMOVE if GetCapture() != window => {
                pane.point_at(Some(pane.in_units(point(l))));
                track(window, TME_LEAVE);
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                // Only something else is above it now if it is still there.
                let mut at = POINT::default();
                let is = GetCursorPos(&mut at).is_ok() && ScreenToClient(window, &mut at).as_bool();
                pane.left_by_mouse(is.then(|| pane.in_units(at)));
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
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
            WM_SETCURSOR if l.0 as u32 & 0xFFFF == HTCLIENT => {
                let mut at = POINT::default();
                let _ = GetCursorPos(&mut at);
                let _ = ScreenToClient(window, &mut at);
                let at = pane.in_units(at);
                let body = pane.body.try_borrow();
                let of = |b: &dyn Body| (b.script().is_some(), b.leads(at).is_some());
                let body = body.ok().and_then(|b| b.as_ref().map(|b| of(&**b)));
                let cursor = match body.unwrap_or_default() {
                    (_, true) => IDC_HAND,
                    (true, _) => IDC_IBEAM,
                    _ => return DefWindowProcW(window, message, w, l),
                };
                SetCursor(LoadCursorW(None, cursor).ok());
                LRESULT(1)
            }
            // A screen reader may put it here whatever is asked.
            WM_SETFOCUS if pane.is_asking() => {
                pane.focus_content();
                LRESULT(0)
            }
            WM_SETFOCUS | WM_KILLFOCUS => {
                pane.redraw_content();
                pane.redraw_status();
                pane.tell_link();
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
        if pane.bare {
            if let Some(done) = pane.hear_button(window, button, message, l) {
                return done;
            }
        }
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
            WM_LBUTTONUP if GetFocus() == window => {
                if matches!(button, Button::Beside(_)) {
                    pane.give_focus(pane.edit.get());
                } else {
                    pane.focus_content();
                }
            }
            WM_SETFOCUS | WM_KILLFOCUS => {
                let to = HWND(w.0 as _);
                if button == Button::Show && message == WM_KILLFOCUS && to != pane.secret.get() {
                    pane.show_secret(false);
                }
                pane.redraw_status();
            }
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
    use safe_read::{Card, Why};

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
        pane.prepare(&tools).unwrap();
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
        let card = Card::of(Some(Why::NoFile), about);
        let subject = Subject {
            what: What::Folder,
            path: Some(r"D:\".into()),
            name: "D:".into(),
            title: "数据 (D:)".into(),
            size: None,
            modified: None,
            id: Vec::new(),
        };
        let body = Info::of(&subject.title, &card, &subject);
        pane.show(text.clone(), Some(Box::new(body)));
        let size = pane.wanted(screen);
        pane.put(place::around(screen.work.middle(), size, screen.work));
        pane.stand();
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
            assert!(system::is_ready(pane.window()), "visible and uncloaked");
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
