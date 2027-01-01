//! The field a secret is written in ([`crate::body::Lock`]). It is a window of its own for each time one is wanted, and of
//! Windows' own kind, so that a screen reader and the input methods know it. Every copy that is made of the secret here is
//! written over, and that of the field before it goes.

use lang::trf;
use windows::core::w;
use windows::Win32::System::DataExchange::IsClipboardFormatAvailable;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::Input::Ime::{
    ImmAssociateContextEx, GCS_RESULTSTR, IACE_DEFAULT, IMR_DOCUMENTFEED, IMR_RECONVERTSTRING,
};
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};

use super::*;

/// What stands for each character.
const DOT: char = '\u{25CF}';

thread_local! {
    static OWN: Cell<bool> = const { Cell::new(false) };
}

/// Whether it is this that changes or reads the text just now, and not the person or Windows.
pub(super) fn is_own() -> bool {
    OWN.get()
}

/// Has all of that be what is written there. It has to end with a 0.
fn set(field: HWND, text: &[u16]) {
    debug_assert_eq!(text.last(), Some(&0));
    let was = OWN.replace(true);
    // SAFETY: the window is this thread's, and the text outlives the call and ends with a 0.
    let _ = unsafe { SetWindowTextW(field, PCWSTR(text.as_ptr())) };
    OWN.set(was);
}

/// Tells the window of it as the field does.
fn tell(field: HWND, what: u32) {
    // SAFETY: the windows are this thread's.
    unsafe {
        if let Ok(parent) = GetParent(field) {
            let (what, from) = (WPARAM((what << 16) as usize), LPARAM(field.0 as isize));
            SendMessageW(parent, WM_COMMAND, Some(what), Some(from));
        }
    }
}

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
        // Windows counts units, of which a character may have two. The characters are counted in `trim`.
        SendMessageW(made, EM_SETLIMITTEXT, Some(WPARAM(2 * lock.most)), None);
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
    let was = OWN.replace(true);
    // SAFETY: the window is this thread's; no more is written than there is room for.
    let units = unsafe {
        let mut units = Units(vec![0; GetWindowTextLengthW(field).max(0) as usize + 1]);
        GetWindowTextW(field, &mut units.0);
        units
    };
    OWN.set(was);
    units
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
    let mut over = vec![u16::from(b'x'); send(field, EM_GETLIMITTEXT, 0, 0).max(0) as usize];
    over.push(0);
    set(field, &over);
    set(field, &[0]);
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
    // Up to the first 0.
    set(field, units);
    send(field, EM_SETSEL, from, from as isize);
    send(field, WM_SETREDRAW, 1, 0);
    // SAFETY: the window is this thread's.
    let _ = unsafe { InvalidateRect(Some(field), None, true) };
    tell(field, EN_CHANGE);
}

fn count(units: &[u16]) -> usize {
    char::decode_utf16(units.iter().copied()).count()
}

/// How many characters are written there.
fn length(field: HWND) -> usize {
    let units = units_of(field);
    count(&units.0[..units.0.len() - 1])
}

/// Takes out what is more than may be there: the last of what was just written, which ends where the next letter goes.
fn trim(field: HWND, is_all: bool) {
    let most = send(field, EM_GETLIMITTEXT, 0, 0).max(0) as usize / 2;
    let units = units_of(field);
    let text = &units.0[..units.0.len() - 1];
    let over = count(text).saturating_sub(most);
    if over == 0 {
        return;
    }
    let end = if is_all {
        text.len()
    } else {
        picked(field).end.min(text.len())
    };
    let from = (0..over).fold(end, |at, _| letter(text, at, true).start);
    cut(field, from..end);
    tell(field, EN_MAXTEXT);
}

/// What is selected, or nothing where the next letter goes.
fn picked(field: HWND) -> Range<usize> {
    let both = send(field, EM_GETSEL, 0, 0) as u32;
    (both & 0xFFFF) as usize..(both >> 16) as usize
}

/// The letter before that place or the one behind it, of which some are two units.
fn letter(units: &[u16], at: usize, before: bool) -> Range<usize> {
    let is_half = |at: usize, of: u16| units.get(at).is_some_and(|unit| unit & 0xFC00 == of);
    if before {
        let is_pair = at > 1 && is_half(at - 1, 0xDC00) && is_half(at - 2, 0xD800);
        at.saturating_sub(if is_pair { 2 } else { 1 })..at
    } else {
        let is_pair = is_half(at, 0xD800) && is_half(at + 1, 0xDC00);
        at..at + if is_pair { 2 } else { 1 }
    }
}

fn choose<T>(field: HWND, how: impl FnOnce(&Cell<(usize, usize)>) -> T) -> Option<T> {
    // SAFETY: only asks, and the window it is in is of `CLASS`.
    let pane = unsafe { GetParent(field).ok().and_then(|parent| of(parent)) };
    pane.map(|pane| how(&pane.chosen))
}

/// Chooses again what was chosen before an input method began.
fn back(field: HWND) {
    if let Some((from, to)) = choose(field, Cell::take).filter(|(from, to)| from < to) {
        send(field, EM_SETSEL, from, to as isize);
    }
}

/// Writes as many dots as there are letters, for whoever asks for the text while it is seen. That is Windows' own text input,
/// which asks as soon as there are no dots any more, for the sake of suggestions. It would keep what it got for as long as the
/// process lives, where nobody can write over it. As many, for it counts in them where the next letter goes.
///
/// # Safety
/// As many units as are said can be written there.
unsafe fn tell_dots(field: HWND, room: usize, to: *mut u16) -> usize {
    if room == 0 || to.is_null() {
        return 0;
    }
    // SAFETY: the window is this thread's.
    let many = unsafe { GetWindowTextLengthW(field) }.max(0) as usize;
    let many = many.min(room - 1);
    for at in 0..many {
        // SAFETY: less than there is room for.
        unsafe { to.add(at).write_unaligned(DOT as u16) };
    }
    // SAFETY: as above.
    unsafe { to.add(many).write_unaligned(0) };
    many
}

/// Does what would leave a part of the secret somewhere, or have it be seen elsewhere, in another way. Whether that is all
/// there is to do.
fn guard(field: HWND, message: u32, w: WPARAM, l: LPARAM) -> bool {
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
                letter(&units_of(field).0, at.start, true)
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
                    letter(&units_of(field).0, at.start, false)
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
        EM_REPLACESEL => {
            cut(field, at());
            false
        }
        // Somebody may think better of it, so what is chosen is there until the letters are. Windows would take it out now.
        WM_IME_STARTCOMPOSITION => {
            let at = at();
            choose(field, |chosen| chosen.set((at.start, at.end)));
            send(field, EM_SETSEL, at.end, at.end as isize);
            false
        }
        WM_IME_COMPOSITION if l.0 as u32 & GCS_RESULTSTR.0 != 0 => {
            back(field);
            cut(field, at());
            false
        }
        WM_IME_ENDCOMPOSITION => {
            back(field);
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

    /// What was written is tried, and nothing else before it is known what came of it.
    pub fn is_busy(&self) -> bool {
        self.lock.borrow().as_ref().is_some_and(|lock| lock.is_busy)
    }

    /// It is about to be tried.
    pub fn send_secret(&self) {
        self.show_secret(false);
        self.sent.set(true);
    }

    /// The lock its content has now. Whether it came or went.
    pub(super) fn renew_lock(&self) -> bool {
        // Nobody can write where the focus never is.
        let lock = self.with_body(|body| body.lock()).flatten();
        let lock = lock.filter(|_| !self.bare);
        let (had, says) = (self.is_locked(), lock.as_ref().map(|l| l.says.clone()));
        if let Some(lock) = lock.as_ref().filter(|_| !had) {
            if let Ok(made) = make(self.window.get(), lock) {
                self.secret.set(made);
                self.over.set(false);
                self.sent.set(false);
                self.chosen.take();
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
                self.give_focus(self.content.get());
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
                self.give_focus(field);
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
            return trf!("用这个{name}打开（Enter）", "Open with {name} (Enter)");
        }
        let is = is_on(self.shows.get());
        trf!("显示{name}：{is}", "Show {name}: {is}")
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

    /// That was not it. What is written next takes its place, unless somebody writes another one already.
    pub fn write_again(&self) {
        // Not if the focus is in another window.
        if self.sent.take() && self.focus().is_some() && self.is_locked() {
            self.focus_field();
        }
    }

    /// More was to be written there than may be. What is to be said of that, unless it was already.
    pub fn is_over(&self) -> Option<String> {
        let was = self.over.replace(true);
        self.redraw_lock();
        self.lock.borrow().as_ref().filter(|_| !was).map(over)
    }

    /// There is something else in it now.
    pub(super) fn is_written(&self) {
        let most = self.lock.borrow().as_ref().map_or(0, |lock| lock.most);
        self.sent.set(false);
        if length(self.secret.get()) < most && self.over.replace(false) {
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
    trf!(
        zh: ("最多 {} 个字符，多出的没有输入", lock.most),
        en: (
            "Up to {}. The rest wasn’t entered",
            lang::count(lock.most, "character", "characters")
        ),
    )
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
            WM_GETTEXT if !is_own() => return LRESULT(tell_dots(window, w.0, l.0 as _) as isize),
            // The same in other ways, of which none is needed: a line of it, and what is around the next letter.
            EM_GETLINE => return LRESULT(0),
            WM_IME_REQUEST if [IMR_RECONVERTSTRING, IMR_DOCUMENTFEED].contains(&(w.0 as u32)) => {
                return LRESULT(0);
            }
            WM_KILLFOCUS => {
                let pane = GetParent(window).ok().and_then(|parent| of(parent));
                if let Some(pane) = pane {
                    let to = HWND(w.0 as _);
                    if to.is_invalid() || to != pane.button(Button::Show) {
                        pane.show_secret(false);
                    }
                }
            }
            _ if guard(window, message, w, l) => return LRESULT(0),
            _ => {}
        }
        let done = DefSubclassProc(window, message, w, l);
        match message {
            WM_CHAR | WM_IME_CHAR | WM_IME_COMPOSITION | WM_PASTE | EM_REPLACESEL => {
                trim(window, false);
            }
            // By another program, which may fill it in.
            WM_SETTEXT if !is_own() => trim(window, true),
            _ => {}
        }
        done
    }
}
