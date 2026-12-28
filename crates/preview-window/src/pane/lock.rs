//! The field a secret is written in ([`crate::body::Lock`]). It is a window of its own for each time one is wanted, and of
//! Windows' own kind, so that a screen reader and the input methods know it. Every copy that is made of the secret here is
//! written over, and that of the field before it goes.

use windows::core::w;
use windows::Win32::System::DataExchange::IsClipboardFormatAvailable;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::Input::Ime::{ImmAssociateContextEx, IACE_DEFAULT};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};

use super::*;

/// What stands for each character.
const DOT: char = '\u{25CF}';

/// What was written, as long as somebody needs it.
pub(crate) struct Secret(String);

impl std::ops::Deref for Secret {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        safe_read::wipe(&mut std::mem::take(&mut self.0).into_bytes());
    }
}

fn make(parent: HWND, lock: &Lock) -> windows::core::Result<HWND> {
    let style = WS_CHILD.0 | WS_CLIPSIBLINGS.0 | (ES_AUTOHSCROLL | ES_PASSWORD) as u32;
    // SAFETY: the window is this thread's, and its procedure lives as long as the process.
    unsafe {
        let module = GetModuleHandleW(None)?;
        let how = WINDOW_STYLE(style);
        let none = WINDOW_EX_STYLE(0);
        let (class, parent, module) = (w!("EDIT"), Some(parent), Some(module.into()));
        let made = CreateWindowExW(
            none, class, None, how, 0, 0, 0, 0, parent, None, module, None,
        )?;
        let _ = SetWindowSubclass(made, Some(procedure), 0, 0);
        SendMessageW(made, EM_SETLIMITTEXT, Some(WPARAM(lock.most)), None);
        // Now it has as much memory as it will ever need.
        wipe(made);
        let _ = call_it(made, lock.name);
        cover(made, true);
        Ok(made)
    }
}

/// Has dots be seen in the place of what is written, or that.
fn cover(field: HWND, is: bool) {
    let dot = if is { DOT as usize } else { 0 };
    // SAFETY: the window is this thread's.
    unsafe {
        SendMessageW(field, EM_SETPASSWORDCHAR, Some(WPARAM(dot)), None);
        // It is a secret also while it is seen: Windows tells no other program what is written there, nor a screen reader.
        let style = GetWindowLongPtrW(field, GWL_STYLE);
        SetWindowLongPtrW(field, GWL_STYLE, style | ES_PASSWORD as isize);
        // Windows takes the input methods from such a field, but a secret may be of any letters.
        let _ = ImmAssociateContextEx(field, HIMC::default(), IACE_DEFAULT);
        let _ = InvalidateRect(Some(field), None, true);
    }
}

/// With a 0 behind it, as Windows writes it.
fn units_of(field: HWND) -> Units {
    // SAFETY: the window is this thread's; no more is written than there is room for.
    unsafe {
        let mut units = Units(vec![0; GetWindowTextLengthW(field).max(0) as usize + 1]);
        GetWindowTextW(field, &mut units.0);
        units
    }
}

/// The same as [`Secret`], as Windows has it.
struct Units(Vec<u16>);

impl Drop for Units {
    fn drop(&mut self) {
        safe_read::wipe_wide(&mut self.0);
    }
}

fn read(field: HWND) -> Secret {
    let units = units_of(field);
    let all = &units.0[..units.0.len() - 1];
    // So long that it never moves, for then a copy would stay behind.
    let mut text = String::with_capacity(all.len() * 3);
    let odd = char::REPLACEMENT_CHARACTER;
    text.extend(char::decode_utf16(all.iter().copied()).map(|c| c.unwrap_or(odd)));
    Secret(text)
}

fn send(field: HWND, message: u32, w: usize, l: isize) -> isize {
    // SAFETY: only for messages that point to nothing.
    unsafe { SendMessageW(field, message, Some(WPARAM(w)), Some(LPARAM(l))) }.0
}

/// Writes over all the memory the field has for its text. That stays where it is and as large as it is from the first time on,
/// for it is moved only when more is written, and made smaller only by what is taken out in Windows' own way ([`cut`]).
fn wipe(field: HWND) {
    let over = "x".repeat(send(field, EM_GETLIMITTEXT, 0, 0).max(0) as usize);
    // SAFETY: the window is this thread's, and the text outlives the call.
    unsafe {
        let _ = SetWindowTextW(field, &HSTRING::from(over));
        let _ = SetWindowTextW(field, w!(""));
    }
}

/// Takes that out of what is written. Windows would keep it, to be able to undo that.
fn cut(field: HWND, part: Range<usize>) {
    let mut units = units_of(field);
    let units = &mut units.0;
    let end = units.len() - 1;
    let (from, to) = (part.start.min(end), part.end.min(end));
    if from >= to {
        return;
    }
    units.copy_within(to.., from);
    send(field, WM_SETREDRAW, 0, 0);
    wipe(field);
    // SAFETY: the window is this thread's, and the text outlives the call and ends with a 0.
    unsafe {
        let _ = SetWindowTextW(field, PCWSTR(units.as_ptr()));
        send(field, EM_SETSEL, from, from as isize);
        send(field, WM_SETREDRAW, 1, 0);
        let _ = InvalidateRect(Some(field), None, true);
    }
}

/// What is selected, or nothing where the next letter goes.
fn picked(field: HWND) -> Range<usize> {
    let both = send(field, EM_GETSEL, 0, 0) as u32;
    (both & 0xFFFF) as usize..(both >> 16) as usize
}

/// The letter before that place or the one behind it, of which some are two units.
fn letter(field: HWND, at: usize, before: bool) -> Range<usize> {
    let units = units_of(field);
    let is_half = |at: usize, of: u16| units.0.get(at).is_some_and(|unit| unit & 0xFC00 == of);
    if before {
        let is_pair = at > 1 && is_half(at - 1, 0xDC00) && is_half(at - 2, 0xD800);
        at.saturating_sub(if is_pair { 2 } else { 1 })..at
    } else {
        let is_pair = is_half(at, 0xD800) && is_half(at + 1, 0xDC00);
        at..at + if is_pair { 2 } else { 1 }
    }
}

/// Does what would leave a part of the secret somewhere, or have it be seen elsewhere, in another way. Whether that is all
/// there is to do.
fn guard(field: HWND, message: u32, w: WPARAM) -> bool {
    const BACK: usize = 0x08;
    const PASTE: usize = 0x16;
    // SAFETY: only asks.
    let held = |key: VIRTUAL_KEY| unsafe { GetKeyState(key.0.into()) } < 0;
    // SAFETY: only asks.
    let can_paste = || unsafe { IsClipboardFormatAvailable(u32::from(CF_UNICODETEXT.0)) }.is_ok();
    // Not for each message: this asks the field itself.
    let at = || picked(field);
    match message {
        WM_COPY | WM_CUT | WM_UNDO | EM_UNDO => true,
        WM_CLEAR => {
            cut(field, at());
            true
        }
        // Without this Ctrl+Backspace writes a letter that nobody sees.
        WM_CHAR if [BACK, 0x7F].contains(&w.0) => {
            let at = at();
            let part = if at.is_empty() {
                letter(field, at.start, true)
            } else {
                at
            };
            cut(field, part);
            true
        }
        WM_CHAR if w.0 >= 0x20 || w.0 == PASTE && can_paste() => {
            cut(field, at());
            false
        }
        // Ctrl with A is of use, with C, X or Z it is not here.
        WM_CHAR => [0x03, 0x18, 0x1A].contains(&w.0),
        WM_KEYDOWN if w.0 == usize::from(VK_DELETE.0) => {
            if !held(VK_SHIFT) {
                let at = at();
                let part = if at.is_empty() {
                    letter(field, at.start, false)
                } else {
                    at
                };
                cut(field, part);
            }
            true
        }
        WM_KEYDOWN if w.0 == usize::from(VK_INSERT.0) && held(VK_CONTROL) => true,
        WM_PASTE if can_paste() => {
            cut(field, at());
            false
        }
        EM_REPLACESEL | WM_IME_STARTCOMPOSITION => {
            cut(field, at());
            false
        }
        _ => false,
    }
}

impl Pane {
    pub fn is_locked(&self) -> bool {
        !self.secret.get().is_invalid()
    }

    /// What is written there, if something like that is wanted.
    pub fn secret(&self) -> Option<Secret> {
        self.is_locked().then(|| read(self.secret.get()))
    }

    /// The lock its content has now. Whether it came or went.
    pub(super) fn renew_lock(&self) -> bool {
        let lock = self.with_body(|body| body.lock()).flatten();
        let (had, says) = (self.is_locked(), lock.as_ref().map(|l| l.says.clone()));
        if let Some(lock) = lock.as_ref().filter(|_| !had) {
            if let Ok(made) = make(self.window.get(), lock) {
                self.secret.set(made);
                self.over.set(false);
                if let Some(fonts) = self.fonts.borrow().as_ref() {
                    dress_field(made, fonts);
                }
            }
        } else if lock.is_none() && had {
            self.end_lock();
        }
        let before = std::mem::replace(&mut *self.lock.borrow_mut(), lock);
        if before.map(|l| l.says) != says {
            self.redraw_lock();
        }
        had != self.is_locked()
    }

    /// What was written there is gone for good.
    pub(super) fn end_lock(&self) {
        let field = self.secret.replace(HWND::default());
        self.lock.take();
        if field.is_invalid() {
            return;
        }
        self.shows.set(false);
        wipe(field);
        // SAFETY: the windows are this thread's.
        unsafe {
            if GetFocus() == field {
                let _ = SetFocus(Some(self.content.get()));
            }
            let _ = DestroyWindow(field);
        }
    }

    /// It is there by now. Whoever is in this window writes in it at once.
    pub(super) fn show_lock(&self) {
        let field = self.secret.get();
        if field.is_invalid() {
            return;
        }
        // SAFETY: the windows are this thread's.
        unsafe {
            let _ = ShowWindow(field, SW_SHOWNA);
            if GetFocus() == self.content.get() {
                let _ = SetFocus(Some(field));
            }
        }
    }

    /// Whether the secret can be read there.
    pub(super) fn shows_secret(&self) -> bool {
        self.shows.get()
    }

    pub(super) fn name_of_lock(&self, button: Button) -> String {
        let lock = self.lock.borrow();
        let name = lock.as_ref().map_or("", |lock| lock.name);
        if button == Button::Unlock {
            return format!("用这个{name}打开（Enter）");
        }
        let is = if self.shows.get() { "开" } else { "关" };
        format!("显示{name}：{is}")
    }

    pub fn show_secret(&self, is: bool) {
        if !self.is_locked() || self.shows.replace(is) == is {
            return;
        }
        cover(self.secret.get(), !is);
        let button = self.button(Button::Show);
        title(button, &self.name_of(Button::Show));
        // SAFETY: the window is this thread's.
        let _ = unsafe { InvalidateRect(Some(button), None, false) };
        self.tell_tip();
        self.redraw_status();
    }

    pub fn turn_secret(&self) {
        self.show_secret(!self.shows.get());
    }

    /// That was not it. What is written next takes its place.
    pub fn write_again(&self) {
        // Not if the focus is in another window.
        if self.focus().is_some() && self.is_locked() {
            self.focus_field();
        }
    }

    /// More was to be written there than may be. What is to be said of that, unless it was already.
    pub fn is_over(&self) -> Option<String> {
        let was = self.over.replace(true);
        self.redraw_lock();
        self.lock.borrow().as_ref().filter(|_| !was).map(over)
    }

    /// There is less of it now.
    pub(super) fn is_written(&self) {
        let most = self.lock.borrow().as_ref().map_or(0, |lock| lock.most);
        // SAFETY: the window is this thread's.
        let length = unsafe { GetWindowTextLengthW(self.secret.get()) }.max(0) as usize;
        if length < most && self.over.replace(false) {
            self.redraw_lock();
        }
    }

    pub(super) fn redraw_lock(&self) {
        self.redraw_part(self.layout().lock);
    }

    pub(super) fn parts_of_lock(&self, layout: &Layout) -> place::Lock {
        let fonts = self.fonts.borrow();
        let high = fonts.as_ref().map_or(0, |fonts| height(*fonts.text));
        layout.locked(high, self.dpi.get())
    }

    pub(super) fn draw_lock(&self, to: HDC, layout: &Layout) {
        let (look, dpi, fonts) = (self.look.get(), self.dpi.get(), self.fonts.borrow());
        let (lock, Some(fonts)) = (self.lock.borrow(), fonts.as_ref()) else {
            return;
        };
        let Some(lock) = lock.as_ref() else {
            return;
        };
        let parts = self.parts_of_lock(layout);
        paint(to, layout.lock, look.back, |dc| {
            // SAFETY: only asks.
            let has_focus = unsafe { GetFocus() } == self.secret.get();
            let (thick, with) = if has_focus {
                (units(2, dpi), look.mark)
            } else {
                (1, look.quiet)
            };
            frame(dc, parts.frame, thick, with);
            let sign = Rect {
                w: parts.line.x - parts.frame.x,
                ..parts.frame
            };
            write_in_the_middle(dc, "\u{E72E}", sign, *fonts.signs, look.quiet);
            let over = self.over.get().then(|| over(lock));
            let says = over.into_iter().chain([lock.says.clone()]);
            let says = says.filter(|says| !says.is_empty());
            for (says, at) in says.zip(parts.says) {
                let says = measured(*fonts.text, |width| shorten(&says, at.w, width));
                write(dc, &says, at, *fonts.text, look.text);
            }
        });
    }
}

fn over(lock: &Lock) -> String {
    format!("最多 {} 个字符，多出的没有输入", lock.most)
}

/// Before Windows' own.
extern "system" fn procedure(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: the window it is in is of `CLASS`.
    unsafe {
        match message {
            // It is one also while it is seen, for whoever asks: a screen reader does so this way.
            EM_GETPASSWORDCHAR => return LRESULT(DOT as isize),
            WM_KILLFOCUS => {
                let pane = GetParent(window).ok().and_then(|parent| of(parent));
                if let Some(pane) = pane {
                    let to = HWND(w.0 as _);
                    if to.is_invalid() || to != pane.button(Button::Show) {
                        pane.show_secret(false);
                    }
                }
            }
            _ if guard(window, message, w) => return LRESULT(0),
            _ => {}
        }
        DefSubclassProc(window, message, w, l)
    }
}
