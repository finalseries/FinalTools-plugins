//! The list beside the content ([`crate::body::Side`]), a window of its own that the content draws the entries of. What a
//! screen reader has of it is a list as any, with the entry the keys are at in it.

use lang::trf;
use windows::core::{implement, IUnknown, IUnknownImpl, Interface, BSTR};
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::SafeArrayCreateVector;
use windows::Win32::System::Variant::{VARIANT, VT_I4, VT_UNKNOWN};
use windows::Win32::UI::Accessibility::*;

use super::*;
use crate::body::{Area, Motion, Side};
use crate::desk::Likings;
use crate::list::List;
use crate::reader::on_screen;
use crate::reading::array;

pub(super) const SIDE: PCWSTR = w!("FinalTools.Preview.Side");

/// The bar at its right, in units. There is room for it always.
const BAR: f32 = 12.0;
/// Around what stands for one entry.
const EDGE: f32 = 4.0;

#[derive(Default)]
pub(super) struct Aside {
    pub window: Cell<HWND>,
    canvas: RefCell<Option<Canvas>>,
    list: Cell<List>,
    /// What of it the content has now, and how the person likes it.
    now: RefCell<Option<Side>>,
    likings: RefCell<Likings>,
    /// The entry the keys are at, once somebody went on from the one that is seen of the content.
    at: Cell<Option<usize>>,
    /// Those that were seen last.
    seen: Cell<(usize, usize)>,
    /// How far below its beginning the mouse holds the bar.
    bar: Cell<Option<f32>>,
    finger: Cell<i32>,
    /// It was called though there is no room for it ([`Side::calls`]).
    called: Cell<bool>,
    /// The entry the mouse is at, and the one of which all is written beside it.
    hot: Cell<Option<usize>>,
    hint: Cell<Option<usize>>,
}

/// What can be done about the list.
pub(crate) enum Turn {
    /// Nothing, and why.
    Not(String),
    /// It can be closed, or opened.
    Can {
        liking: &'static str,
        name: &'static str,
        open: bool,
    },
    /// It was called for a moment, or that is over.
    Called { name: &'static str, open: bool },
}

impl Pane {
    /// How the person likes the lists in this window.
    pub fn like(&self, likings: &Likings) {
        self.side.likings.borrow_mut().clone_from(likings);
    }

    /// Whether the content has one. Beside the results only if it could be seen there.
    pub fn has_side(&self) -> bool {
        let side = self.side.now.borrow();
        side.as_ref().is_some_and(|side| {
            let has_room = || place::has_beside(self.inside().w, side.width, self.dpi.get());
            !self.bare || side.calls || has_room()
        })
    }

    /// Its width in units, if it is to be seen.
    pub(super) fn side_width(&self) -> Option<i32> {
        let side = self.side.now.borrow();
        let side = side.as_ref().filter(|side| side.not.is_none())?;
        let is_liked = self.side.likings.borrow().get(side.liking) != Some(&0);
        is_liked.then_some(side.width)
    }

    /// The same if it was called where there is no room for it.
    pub(super) fn called_width(&self) -> Option<i32> {
        let side = self.side.now.borrow();
        let side = side.as_ref().filter(|side| side.not.is_none())?;
        self.side.called.get().then_some(side.width)
    }

    pub fn is_called(&self) -> bool {
        self.side.called.get()
    }

    /// It is not needed any more. Whether it was there.
    pub fn end_call(&self) -> bool {
        let was = self.side.called.take();
        if was {
            self.rearrange();
        }
        was
    }

    /// As soon as there is room for it, or nothing in it, it is there or not as the person likes it.
    pub(super) fn recall_side(&self) {
        if !self.side.called.get() {
            return;
        }
        let width = self.called_width();
        let has_room = |width| self.layout_without().beside(width, self.dpi.get());
        if width.is_none_or(has_room) {
            self.side.called.set(false);
        }
    }

    pub(super) fn is_side_open(&self) -> bool {
        // SAFETY: only asks.
        let style = unsafe { GetWindowLongPtrW(self.side.window.get(), GWL_STYLE) };
        style as u32 & WS_VISIBLE.0 != 0
    }

    pub(super) fn name_of_side(&self) -> String {
        let side = self.side.now.borrow();
        let name = side.as_ref().map_or("", |side| side.name);
        let is = is_on(self.is_side_open());
        trf!("{name}（T）：{is}", "{name} (T): {is}")
    }

    /// None if the content has no such thing.
    pub fn turn_side(&self) -> Option<Turn> {
        let borrowed = self.side.now.borrow();
        let side = borrowed.as_ref()?;
        if let Some(not) = &side.not {
            return Some(Turn::Not(not.clone()));
        }
        let mut inside = self.layout_without();
        if !inside.beside(side.width, self.dpi.get()) {
            let name = side.name;
            if side.calls {
                let open = !self.side.called.get();
                drop(borrowed);
                self.side.called.set(open);
                self.rearrange();
                if open {
                    // It is only there for that.
                    self.give_focus(self.side.window.get());
                }
                return Some(Turn::Called { name, open });
            }
            return Some(Turn::Not(trf!(
                "窗口太窄，放不下{name}，请先加宽窗口",
                "There’s no room for “{name}”. Make the window wider first"
            )));
        }
        Some(Turn::Can {
            liking: side.liking,
            name: side.name,
            open: self.is_side_open(),
        })
    }

    /// It is liked otherwise by now.
    pub fn rearrange(&self) {
        self.arrange();
        self.redraw();
    }

    /// Another content has nothing to do with where one was in the list.
    pub(super) fn reset_side(&self) {
        self.side.at.set(None);
        self.side.bar.set(None);
        self.side.called.set(false);
        self.hint_side(None);
    }

    /// The list its content has now. Whether something else around it has to be drawn for that.
    pub(super) fn renew_side(&self) -> bool {
        let side = self.with_body(|body| body.side()).flatten();
        let width = self.side_width();
        let before = std::mem::replace(&mut *self.side.now.borrow_mut(), side);
        let side = self.side.now.borrow();
        if *side == before {
            return false;
        }
        let (now, was) = (side.as_ref(), before.as_ref());
        let of = |side: Option<&Side>| side.and_then(|side| side.now);
        if let Some(n) = of(now).filter(|_| of(now) != of(was)) {
            // Whoever goes through the content sees where that is.
            let mut list = self.list();
            list.show(n);
            self.side.list.set(list);
            if !self.has_side_focus() {
                self.side.at.set(None);
            }
        }
        let count = |side: Option<&Side>| side.map(|side| side.count);
        let is_other = count(now) != count(was);
        let changed = now.is_some() != was.is_some() || width != self.side_width();
        self.redraw_side();
        if is_other {
            self.tell_count();
        }
        changed
    }

    pub(super) fn has_side_focus(&self) -> bool {
        // SAFETY: only asks.
        unsafe { GetFocus() == self.side.window.get() }
    }

    /// As it is now, in units.
    fn list(&self) -> List {
        let mut inside = RECT::default();
        // SAFETY: the window is this thread's.
        let _ = unsafe { GetClientRect(self.side.window.get(), &mut inside) };
        let high = inside.bottom as f32 * 96.0 / self.dpi.get() as f32;
        let mut list = self.side.list.get();
        if let Some(side) = self.side.now.borrow().as_ref() {
            list.set(side.count, side.entry, high);
        }
        list
    }

    /// The entry the keys are at.
    fn side_at(&self) -> Option<usize> {
        let side = self.side.now.borrow();
        let side = side.as_ref().filter(|side| side.count > 0)?;
        let at = self.side.at.get().or(side.now).unwrap_or(0);
        Some(at.min(side.count - 1))
    }

    pub fn redraw_side(&self) {
        // SAFETY: the window is this thread's.
        let _ = unsafe { InvalidateRect(Some(self.side.window.get()), None, false) };
    }

    /// Has it be where it is to be, or nowhere. Whether it came or went.
    pub(super) fn put_side(&self, at: Rect) -> bool {
        let (window, had, has) = (self.side.window.get(), self.is_side_open(), at.w > 0);
        if has {
            put(window, at);
        }
        if had == has {
            return false;
        }
        if has {
            let name = self.side.now.borrow().as_ref().map_or("", |side| side.name);
            title(window, name);
            // Where one is in the content is seen in it at once.
            let (mut list, now) = (self.list(), self.side_at());
            now.map(|n| list.show(n));
            self.side.list.set(list);
        }
        let had_focus = self.has_side_focus();
        // SAFETY: the window is this thread's.
        let _ = unsafe { ShowWindow(window, if has { SW_SHOWNA } else { SW_HIDE }) };
        if !has {
            if had_focus {
                self.focus_content();
            }
            self.close_side();
        }
        true
    }

    /// Nothing of it is seen: neither it nor the content needs what it was drawn of.
    fn close_side(&self) {
        self.hint_side(None);
        self.side.canvas.take();
        self.side.seen.set((0, 0));
        self.side.at.set(None);
        if let Ok(body) = self.body.try_borrow() {
            if let Some(body) = body.as_ref() {
                body.aside(0..0, 1.0);
            }
        }
        told(Event::Drawn(self.id));
    }

    /// Another device is needed, or there is none any more.
    pub(super) fn lose_side(&self) {
        self.side.canvas.take();
        self.redraw_side();
    }

    pub(super) fn end_side(&self) {
        self.side.canvas.take();
        self.side.now.take();
        // SAFETY: as Windows wants to be told of it.
        unsafe {
            UiaReturnRawElementProvider(self.side.window.get(), WPARAM(0), LPARAM(0), None);
        }
    }

    fn draw_side(&self) {
        if !self.is_side_open() {
            return;
        }
        let tools = self.canvas.borrow().as_ref().map(|canvas| canvas.tools());
        let (Some(tools), window) = (tools, self.side.window.get()) else {
            return;
        };
        let Ok(mut canvas) = self.side.canvas.try_borrow_mut() else {
            return;
        };
        if canvas.is_none() {
            match Canvas::new(tools, window) {
                Ok(made) => *canvas = Some(made),
                Err(_) => return told(Event::Lost),
            }
        }
        let list = self.list();
        self.side.list.set(list);
        let (body, side) = (self.body.borrow(), self.side.now.borrow());
        let (Some(body), Some(side), Some(canvas)) =
            (body.as_ref(), side.as_ref(), canvas.as_mut())
        else {
            return;
        };
        let mut inside = RECT::default();
        // SAFETY: the window is this thread's.
        let _ = unsafe { GetClientRect(window, &mut inside) };
        let size = (inside.right.max(0) as u32, inside.bottom.max(0) as u32);
        let (look, dpi) = (self.look.get(), self.dpi.get());
        let (scale, seen) = (dpi as f32 / 96.0, list.seen());
        let is_news = self.side.seen.replace((seen.start, seen.end)) != (seen.start, seen.end);
        body.aside(seen.clone(), scale);
        let at = self
            .side_at()
            .filter(|_| self.keyboard.get() && self.has_side_focus());
        let drawn = canvas.draw(size, dpi, &look, |to, area| {
            for n in seen {
                let entry = Area {
                    x: EDGE,
                    // On a dot, so that what is drawn of dots is as clear as it is.
                    y: ((list.top(n) + EDGE / 2.0) * scale).round() / scale,
                    w: area.w - BAR - 2.0 * EDGE,
                    h: side.entry - EDGE,
                };
                let is_now = side.now == Some(n);
                if is_now {
                    to.fill(entry, look.on);
                }
                body.draw_entry(to, n, entry, if is_now { look.on_on } else { look.text });
                if at == Some(n) {
                    mark(to, entry, if is_now { look.on_on } else { look.mark });
                }
            }
            let right = area.w - 1.0;
            let edge = Area {
                x: right,
                w: 1.0,
                ..area
            };
            to.fill(edge, look.line);
            if let Some((from, high)) = list.bar() {
                let bar = Area {
                    x: area.w - BAR + 3.0,
                    y: from,
                    w: BAR - 6.0,
                    h: high,
                };
                to.fill(bar, look.quiet);
            }
        });
        if drawn.is_err() {
            told(Event::Lost);
        }
        let of = at.or(self.side.hint.get());
        self.hint_side(of);
        // It may want something for those that are seen now.
        if is_news || body.due().is_some() {
            told(Event::Drawn(self.id));
        }
    }

    /// Has all of that entry be read below it, if there was no room for that in it, or of none.
    fn hint_side(&self, n: Option<usize>) {
        let text = n.and_then(|n| self.body.try_borrow().ok()?.as_ref()?.hint(n));
        let n =
            n.filter(|n| text.is_some() && self.is_side_open() && self.list().seen().contains(n));
        if self.side.hint.replace(n) == n {
            return;
        }
        let window = self.side.window.get();
        let at = n.map(|n| {
            let place = self.place_of(n);
            let mut at = POINT {
                x: place.left + units(16, self.dpi.get()),
                y: place.bottom,
            };
            // SAFETY: the window is this thread's.
            let _ = unsafe { ClientToScreen(window, &mut at) };
            at
        });
        self.follow_tip(at.zip(text));
    }

    /// The mouse is there. What there is no room for is written beside it once it stays.
    fn hover_side(&self, at: Option<(f32, f32)>) {
        let hot = at.and_then(|at| self.entry_at(at));
        if self.side.hot.replace(hot) == hot && at.is_some() {
            return;
        }
        self.hint_side(None);
        if at.is_some() {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_HOVER | TME_LEAVE,
                hwndTrack: self.side.window.get(),
                dwHoverTime: HOVER_DEFAULT,
            };
            // SAFETY: the structure outlives the call.
            let _ = unsafe { TrackMouseEvent(&mut track) };
        }
    }

    // ---- what the person does ----

    fn move_side(&self, how: impl FnOnce(&mut List) -> bool) {
        let mut list = self.list();
        let moved = how(&mut list);
        self.side.list.set(list);
        if moved {
            self.hint_side(None);
            self.redraw_side();
        }
    }

    pub fn side_moved(&self, motion: Motion) {
        let Some((at, side)) = self.side_at().zip(self.side.now.borrow().clone()) else {
            return;
        };
        let (last, page) = (side.count - 1, self.list().page());
        let to = match motion {
            Motion::Up => at.saturating_sub(1),
            Motion::Down => at + 1,
            Motion::PageUp => at.saturating_sub(page),
            Motion::PageDown => at + page,
            Motion::Home => 0,
            Motion::End => last,
            Motion::Left | Motion::Right => return,
        };
        self.keyboard.set(true);
        self.go_aside(to.min(last));
    }

    /// The keys are at that one now.
    fn go_aside(&self, n: usize) {
        self.side.at.set(Some(n));
        self.move_side(|list| list.show(n));
        self.redraw_side();
        self.tell_focus();
    }

    /// The entry Enter is for.
    pub fn picked(&self) -> Option<usize> {
        self.side_at().filter(|_| self.is_side_open())
    }

    /// Whether the wheel was turned over the list, which is then moved.
    pub(super) fn wheel_side(&self, w: WPARAM, l: LPARAM) -> bool {
        let (at, mut inside) = (point(l), RECT::default());
        // SAFETY: only asks.
        let is_there = unsafe {
            let _ = GetWindowRect(self.side.window.get(), &mut inside);
            self.is_side_open() && PtInRect(&inside, at).as_bool()
        };
        // With Ctrl the content is made larger, wherever the mouse is.
        if !is_there || w.0 as u32 & MK_CONTROL.0 != 0 {
            return false;
        }
        self.move_side(|list| list.by(-notches(w) * NOTCH));
        true
    }

    /// Where the bar begins, right of the entries.
    fn bar_at(&self) -> f32 {
        let mut inside = RECT::default();
        // SAFETY: the window is this thread's.
        let _ = unsafe { GetClientRect(self.side.window.get(), &mut inside) };
        inside.right as f32 * 96.0 / self.dpi.get() as f32 - BAR
    }

    /// The entry at that place.
    fn entry_at(&self, (x, y): (f32, f32)) -> Option<usize> {
        self.list().at(y).filter(|_| x < self.bar_at())
    }

    fn hold_side(&self, x: f32, y: f32) {
        let list = self.list();
        if x >= self.bar_at() {
            if let Some((from, bar)) = list.bar() {
                // Beside it, its middle goes there.
                let is_on = (from..from + bar).contains(&y);
                let held = if is_on { y - from } else { bar / 2.0 };
                self.side.bar.set(Some(held));
                self.move_side(|list| list.drag(y - held));
            }
        } else if let Some(n) = list.at(y) {
            told(Event::Pick(self.id, n));
        }
    }

    // ---- what a screen reader is told ----

    fn tell_focus(&self) {
        let Some(n) = self.side_at() else {
            return;
        };
        // SAFETY: only tells.
        unsafe {
            if UiaClientsAreListening().as_bool() {
                let entry: IRawElementProviderSimple =
                    Entry(self.side.window.get().0 as isize, n).into();
                let _ = UiaRaiseAutomationEvent(&entry, UIA_AutomationFocusChangedEventId);
            }
        }
    }

    fn tell_count(&self) {
        // SAFETY: only tells.
        unsafe {
            if self.is_side_open() && UiaClientsAreListening().as_bool() {
                let all: IRawElementProviderSimple = All(self.side.window.get().0 as isize).into();
                let how = StructureChangeType_ChildrenInvalidated;
                let _ = UiaRaiseStructureChangedEvent(&all, how, std::ptr::null_mut(), 0);
            }
        }
    }

    /// Where an entry is in its window, as far as it is seen.
    fn place_of(&self, n: usize) -> RECT {
        let (list, mut inside) = (self.list(), RECT::default());
        // SAFETY: the window is this thread's.
        let _ = unsafe { GetClientRect(self.side.window.get(), &mut inside) };
        let dot = |y: f32| ((y * self.dpi.get() as f32 / 96.0) as i32).clamp(0, inside.bottom);
        RECT {
            left: 0,
            top: dot(list.top(n)),
            right: (self.bar_at() * self.dpi.get() as f32 / 96.0) as i32,
            bottom: dot(list.top(n + 1)),
        }
    }
}

pub(super) extern "system" fn side_procedure(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
) -> LRESULT {
    const DONE: LRESULT = LRESULT(0);
    // SAFETY: the window it is in is of `CLASS`.
    unsafe {
        let pane = GetParent(window).ok().and_then(|parent| of(parent));
        let Some(pane) = pane.filter(|pane| pane.side.window.get() == window) else {
            return DefWindowProcW(window, message, w, l);
        };
        match message {
            WM_GETOBJECT if l.0 as i32 == UiaRootObjectId => {
                let all: IRawElementProviderSimple = All(window.0 as isize).into();
                UiaReturnRawElementProvider(window, w, l, &all)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                pane.draw_side();
                let _ = ValidateRect(Some(window), None);
                DONE
            }
            WM_SIZE => {
                pane.draw_side();
                DONE
            }
            WM_LBUTTONDOWN => {
                pane.keyboard.set(false);
                SetCapture(window);
                let (x, y) = pane.in_units(point(l));
                pane.hold_side(x, y);
                DONE
            }
            WM_MOUSEMOVE if GetCapture() == window => {
                if let Some(held) = pane.side.bar.get() {
                    let (_, y) = pane.in_units(point(l));
                    pane.move_side(|list| list.drag(y - held));
                }
                DONE
            }
            WM_MOUSEMOVE => {
                pane.hover_side(Some(pane.in_units(point(l))));
                DONE
            }
            WM_MOUSEHOVER => {
                pane.hint_side(pane.entry_at(pane.in_units(point(l))));
                DONE
            }
            WM_MOUSELEAVE => {
                pane.hover_side(None);
                DONE
            }
            WM_LBUTTONUP if GetCapture() == window => {
                let _ = ReleaseCapture();
                DONE
            }
            WM_CAPTURECHANGED => {
                pane.side.bar.set(None);
                DONE
            }
            WM_GESTURENOTIFY => {
                let up = GESTURECONFIG {
                    dwID: GID_PAN,
                    dwWant: MOVES,
                    dwBlock: GUTTER,
                };
                let _ = SetGestureConfig(window, 0, &[up], size_of::<GESTURECONFIG>() as u32);
                DefWindowProcW(window, message, w, l)
            }
            WM_GESTURE => {
                let handle = HGESTUREINFO(l.0 as _);
                let mut how = GESTUREINFO {
                    cbSize: size_of::<GESTUREINFO>() as u32,
                    ..GESTUREINFO::default()
                };
                if GetGestureInfo(handle, &mut how).is_err() || how.dwID != GID_PAN.0 {
                    return DefWindowProcW(window, message, w, l);
                }
                let _ = CloseGestureInfoHandle(handle);
                let to = i32::from(how.ptsLocation.y);
                let from = pane.side.finger.replace(to);
                if how.dwFlags & GF_BEGIN == 0 {
                    let (_, by) = pane.in_units(POINT { x: 0, y: from - to });
                    pane.move_side(|list| list.by(by));
                }
                DONE
            }
            WM_SETFOCUS | WM_KILLFOCUS => {
                if message == WM_SETFOCUS {
                    if let Some(n) = pane.side_at() {
                        pane.move_side(|list| list.show(n));
                    }
                    pane.tell_focus();
                } else {
                    pane.hint_side(None);
                }
                pane.redraw_side();
                pane.redraw_status();
                DONE
            }
            WM_MOUSEWHEEL => {
                pane.wheel(w, l);
                DONE
            }
            _ => DefWindowProcW(window, message, w, l),
        }
    }
}

// ---- for a screen reader ----

/// Asks the window, on its thread. It may be gone, or be something else by now.
fn ask<T>(window: isize, how: impl FnOnce(&Pane, &Side) -> Option<T>) -> windows::core::Result<T> {
    let gone = || windows::core::HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32).into();
    let pane = with_content(system::window(window)).ok_or_else(gone)?;
    let side = pane.side.now.try_borrow().map_err(|_| gone())?.clone();
    side.and_then(|side| how(&pane, &side)).ok_or_else(gone)
}

fn none<T>() -> windows::core::Result<T> {
    Err(windows::core::Error::empty())
}

#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IRawElementProviderFragmentRoot,
    ISelectionProvider
)]
struct All(isize);

/// The entry with this number, whatever stands there now.
#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    ISelectionItemProvider,
    IInvokeProvider,
    IScrollItemProvider
)]
struct Entry(isize, usize);

impl Entry {
    /// As [`ask`]. A screen reader may still hold one that is not there any more.
    fn ask<T>(&self, how: impl FnOnce(&Pane, &Side) -> Option<T>) -> windows::core::Result<T> {
        ask(self.0, |pane, side| {
            (self.1 < side.count).then(|| how(pane, side)).flatten()
        })
    }
}

/// That one, if it is there.
fn entry(window: isize, n: usize) -> windows::core::Result<IRawElementProviderFragment> {
    match ask(window, |_, side| Some(n < side.count)) {
        Ok(true) => Ok(Entry(window, n).into()),
        _ => none(),
    }
}

const OPTIONS: ProviderOptions =
    ProviderOptions(ProviderOptions_ServerSideProvider.0 | ProviderOptions_UseComThreading.0);

impl IRawElementProviderSimple_Impl for All_Impl {
    fn ProviderOptions(&self) -> windows::core::Result<ProviderOptions> {
        Ok(OPTIONS)
    }

    fn GetPatternProvider(&self, what: UIA_PATTERN_ID) -> windows::core::Result<IUnknown> {
        if what != UIA_SelectionPatternId {
            return none();
        }
        self.to_interface::<ISelectionProvider>().cast()
    }

    fn GetPropertyValue(&self, what: UIA_PROPERTY_ID) -> windows::core::Result<VARIANT> {
        Ok(if what == UIA_ControlTypePropertyId {
            UIA_ListControlTypeId.0.into()
        } else if what == UIA_IsKeyboardFocusablePropertyId {
            true.into()
        } else if what == UIA_HasKeyboardFocusPropertyId {
            ask(self.0, |pane, _| Some(pane.has_side_focus()))?.into()
        } else {
            // The name is that of the window.
            VARIANT::default()
        })
    }

    fn HostRawElementProvider(&self) -> windows::core::Result<IRawElementProviderSimple> {
        // SAFETY: only asks, of a window of this thread's.
        unsafe { UiaHostProviderFromHwnd(system::window(self.0)) }
    }
}

impl IRawElementProviderFragment_Impl for All_Impl {
    fn Navigate(
        &self,
        way: NavigateDirection,
    ) -> windows::core::Result<IRawElementProviderFragment> {
        if way == NavigateDirection_FirstChild {
            entry(self.0, 0)
        } else if way == NavigateDirection_LastChild {
            entry(self.0, ask(self.0, |_, side| side.count.checked_sub(1))?)
        } else {
            none()
        }
    }

    fn GetRuntimeId(&self) -> windows::core::Result<*mut SAFEARRAY> {
        none()
    }

    fn BoundingRectangle(&self) -> windows::core::Result<UiaRect> {
        let mut inside = RECT::default();
        // SAFETY: only asks.
        let _ = unsafe { GetClientRect(system::window(self.0), &mut inside) };
        Ok(on_screen(self.0, inside))
    }

    fn GetEmbeddedFragmentRoots(&self) -> windows::core::Result<*mut SAFEARRAY> {
        none()
    }

    fn SetFocus(&self) -> windows::core::Result<()> {
        // Windows does so for a window.
        Ok(())
    }

    fn FragmentRoot(&self) -> windows::core::Result<IRawElementProviderFragmentRoot> {
        Ok(self.to_interface())
    }
}

impl IRawElementProviderFragmentRoot_Impl for All_Impl {
    fn ElementProviderFromPoint(
        &self,
        x: f64,
        y: f64,
    ) -> windows::core::Result<IRawElementProviderFragment> {
        let mut at = POINT {
            x: x as i32,
            y: y as i32,
        };
        // SAFETY: only asks.
        let _ = unsafe { ScreenToClient(system::window(self.0), &mut at) };
        let mut inside = RECT::default();
        // SAFETY: only asks.
        let is_there = unsafe {
            GetClientRect(system::window(self.0), &mut inside).is_ok()
                && PtInRect(&inside, at).as_bool()
        };
        if !is_there {
            return none();
        }
        match ask(self.0, |pane, _| pane.entry_at(pane.in_units(at))) {
            Ok(n) => entry(self.0, n),
            // The bar, or below the last one.
            Err(_) => Ok(self.to_interface()),
        }
    }

    fn GetFocus(&self) -> windows::core::Result<IRawElementProviderFragment> {
        let at = ask(self.0, |pane, _| {
            pane.side_at().filter(|_| pane.has_side_focus())
        });
        at.map_or_else(|_| none(), |n| entry(self.0, n))
    }
}

impl ISelectionProvider_Impl for All_Impl {
    fn GetSelection(&self) -> windows::core::Result<*mut SAFEARRAY> {
        let now = ask(self.0, |_, side| Some(side.now))?;
        let Some(n) = now else {
            // SAFETY: makes one with nothing in it, which is the caller's.
            return Ok(unsafe { SafeArrayCreateVector(VT_UNKNOWN, 0, 0) });
        };
        let one: IRawElementProviderSimple = Entry(self.0, n).into();
        array(VT_UNKNOWN, [one.as_raw().cast_const().cast()].into_iter())
    }

    fn CanSelectMultiple(&self) -> windows::core::Result<windows::core::BOOL> {
        Ok(false.into())
    }

    fn IsSelectionRequired(&self) -> windows::core::Result<windows::core::BOOL> {
        Ok(false.into())
    }
}

impl IRawElementProviderSimple_Impl for Entry_Impl {
    fn ProviderOptions(&self) -> windows::core::Result<ProviderOptions> {
        Ok(OPTIONS)
    }

    fn GetPatternProvider(&self, what: UIA_PATTERN_ID) -> windows::core::Result<IUnknown> {
        if what == UIA_SelectionItemPatternId {
            self.to_interface::<ISelectionItemProvider>().cast()
        } else if what == UIA_InvokePatternId {
            self.to_interface::<IInvokeProvider>().cast()
        } else if what == UIA_ScrollItemPatternId {
            self.to_interface::<IScrollItemProvider>().cast()
        } else {
            none()
        }
    }

    fn GetPropertyValue(&self, what: UIA_PROPERTY_ID) -> windows::core::Result<VARIANT> {
        let n = self.1;
        Ok(if what == UIA_NamePropertyId {
            let name = |pane: &Pane, _: &Side| {
                let body = pane.body.try_borrow().ok()?;
                Some(body.as_ref()?.entry(n))
            };
            BSTR::from(self.ask(name)?).into()
        } else if what == UIA_ControlTypePropertyId {
            UIA_ListItemControlTypeId.0.into()
        } else if [
            UIA_IsControlElementPropertyId,
            UIA_IsContentElementPropertyId,
            UIA_IsKeyboardFocusablePropertyId,
        ]
        .contains(&what)
        {
            true.into()
        } else if what == UIA_HasKeyboardFocusPropertyId {
            let is_it =
                |pane: &Pane, _: &Side| Some(pane.side_at() == Some(n) && pane.has_side_focus());
            self.ask(is_it)?.into()
        } else if what == UIA_LevelPropertyId {
            let level = |pane: &Pane, _: &Side| pane.body.try_borrow().ok()?.as_ref()?.level(n);
            match self.ask(|pane, side| Some(level(pane, side)))? {
                Some(level) => (level as i32).into(),
                None => VARIANT::default(),
            }
        } else if what == UIA_PositionInSetPropertyId {
            (n as i32 + 1).into()
        } else if what == UIA_SizeOfSetPropertyId {
            self.ask(|_, side| Some(side.count as i32))?.into()
        } else if what == UIA_IsOffscreenPropertyId {
            self.ask(|pane, _| Some(!pane.list().seen().contains(&n)))?
                .into()
        } else {
            VARIANT::default()
        })
    }

    fn HostRawElementProvider(&self) -> windows::core::Result<IRawElementProviderSimple> {
        none()
    }
}

impl IRawElementProviderFragment_Impl for Entry_Impl {
    fn Navigate(
        &self,
        way: NavigateDirection,
    ) -> windows::core::Result<IRawElementProviderFragment> {
        if way == NavigateDirection_Parent {
            Ok(All(self.0).into())
        } else if way == NavigateDirection_NextSibling {
            entry(self.0, self.1 + 1)
        } else if way == NavigateDirection_PreviousSibling {
            self.1
                .checked_sub(1)
                .map_or_else(none, |n| entry(self.0, n))
        } else {
            none()
        }
    }

    fn GetRuntimeId(&self) -> windows::core::Result<*mut SAFEARRAY> {
        let id = [UiaAppendRuntimeId as i32, self.1 as i32];
        array(VT_I4, id.iter().map(|part| std::ptr::from_ref(part).cast()))
    }

    fn BoundingRectangle(&self) -> windows::core::Result<UiaRect> {
        let at = self.ask(|pane, _| Some(pane.place_of(self.1)))?;
        Ok(on_screen(self.0, at))
    }

    fn GetEmbeddedFragmentRoots(&self) -> windows::core::Result<*mut SAFEARRAY> {
        none()
    }

    fn SetFocus(&self) -> windows::core::Result<()> {
        self.ask(|pane, _| {
            pane.give_focus(pane.side.window.get());
            pane.go_aside(self.1);
            Some(())
        })
    }

    fn FragmentRoot(&self) -> windows::core::Result<IRawElementProviderFragmentRoot> {
        Ok(All(self.0).into())
    }
}

impl ISelectionItemProvider_Impl for Entry_Impl {
    fn Select(&self) -> windows::core::Result<()> {
        self.ask(|pane, _| {
            told(Event::Pick(pane.id, self.1));
            Some(())
        })
    }

    fn AddToSelection(&self) -> windows::core::Result<()> {
        // There is only one at a time.
        match self.ask(|_, side| Some(side.now))? {
            Some(n) if n == self.1 => Ok(()),
            Some(_) => Err(windows::core::HRESULT(UIA_E_INVALIDOPERATION as i32).into()),
            None => self.Select(),
        }
    }

    fn RemoveFromSelection(&self) -> windows::core::Result<()> {
        // One is always seen.
        Err(windows::core::HRESULT(UIA_E_INVALIDOPERATION as i32).into())
    }

    fn IsSelected(&self) -> windows::core::Result<windows::core::BOOL> {
        self.ask(|_, side| Some((side.now == Some(self.1)).into()))
    }

    fn SelectionContainer(&self) -> windows::core::Result<IRawElementProviderSimple> {
        Ok(All(self.0).into())
    }
}

impl IInvokeProvider_Impl for Entry_Impl {
    fn Invoke(&self) -> windows::core::Result<()> {
        self.Select()
    }
}

impl IScrollItemProvider_Impl for Entry_Impl {
    fn ScrollIntoView(&self) -> windows::core::Result<()> {
        self.ask(|pane, _| {
            pane.move_side(|list| list.show(self.1));
            Some(())
        })
    }
}
