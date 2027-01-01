//! Where it is asked whether an address is to be opened ([`Address`]). It is a part of the window like its buttons, so that no
//! content can cover it, change it or look like it from within. The address and what there is to say of it are in fields of
//! Windows' own that nobody can write in: they can be scrolled, gone through by keys, and are known to a screen reader.

use lang::tr;

use super::*;
use crate::body::{brief_address, Address, Remark, LONGEST_ADDRESS};

/// So many lines there are at most of the address, and of the rest.
const LINES: [i32; 2] = [6, 5];

#[derive(Default)]
pub(super) struct Asked {
    now: RefCell<Option<Address>>,
    /// The address, and what there is to say of it.
    pub fields: Cell<[HWND; 2]>,
    /// How high they are when they are so wide with letters of that scale.
    high: Cell<(i32, u32, [i32; 2])>,
}

/// What is asked, or why nothing is.
fn title_of(address: &Address) -> &'static str {
    match address.not {
        Some(why) => why.s(),
        None if address.is_mail => tr!(
            "用邮件程序打开这个地址吗？",
            "Open this address in your mail app?"
        ),
        None => tr!(
            "用浏览器打开这个网址吗？",
            "Open this link in your browser?"
        ),
    }
}

fn lines_of(address: &Address) -> Vec<String> {
    let mut says: Vec<_> = address.says.iter().map(Remark::text).collect();
    if address.to.chars().nth(LONGEST_ADDRESS).is_some() {
        says.push(
            tr!(
                "这里只显示前 2,048 个字符，复制可以得到全部。",
                "Only the first 2,048 characters are shown here. Copy the link to get all of it."
            )
            .into(),
        );
    }
    says
}

fn says_of(address: &Address) -> String {
    lines_of(address).join("\r\n")
}

/// How high that is in rows as wide as this, broken as a field does.
fn tall(font: HFONT, text: &str, w: i32) -> i32 {
    if text.is_empty() {
        return 0;
    }
    let mut text: Vec<u16> = text.encode_utf16().collect();
    let mut at = RECT {
        right: w,
        ..RECT::default()
    };
    // SAFETY: the context is as it was in the end, and let go of. The text is only measured.
    unsafe {
        let dc = GetDC(None);
        let before = SelectObject(dc, font.into());
        let how = DT_CALCRECT | DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX;
        DrawTextW(dc, &mut text, &mut at, how);
        SelectObject(dc, before);
        ReleaseDC(None, dc);
    }
    at.bottom
}

/// The buttons of it, as they are seen from the left.
const BUTTONS: [Button; 3] = [Button::Follow, Button::Address, Button::Cancel];

impl Button {
    pub fn is_asked(self) -> bool {
        BUTTONS.contains(&self)
    }
}

impl Pane {
    pub fn is_asking(&self) -> bool {
        self.asked.now.borrow().is_some()
    }

    /// What is asked about now.
    pub fn address(&self) -> Option<Address> {
        self.asked.now.borrow().clone()
    }

    /// It can be opened, and is not only there to be read.
    pub(super) fn can_follow(&self) -> bool {
        let now = self.asked.now.borrow();
        now.as_ref().is_some_and(|address| address.not.is_none())
    }

    /// Asks about that, or not any more. Whoever is in this window is at the button that opens nothing then, and at the content
    /// after that. What is to be read aloud.
    pub fn ask(&self, address: Option<Address>) -> String {
        let is_here = self.focus().is_some();
        let says = address.as_ref().map_or(String::new(), |address| {
            let first = [title_of(address).into(), brief_address(&address.to)];
            crate::sentences(first.into_iter().chain(lines_of(address)))
        });
        self.set_asked(address);
        self.label();
        self.arrange();
        if is_here {
            self.focus_content();
        }
        self.redraw();
        says
    }

    pub(super) fn set_asked(&self, address: Option<Address>) {
        let [to, says] = self.asked.fields.get();
        let is = address.is_some();
        let texts = address.as_ref().map(|address| {
            let to = &address.to;
            let end = to.char_indices().nth(LONGEST_ADDRESS).map(|(at, _)| at);
            (to[..end.unwrap_or(to.len())].to_owned(), says_of(address))
        });
        let (address_text, says_text) = texts.unwrap_or_default();
        self.asked.high.take();
        title(to, &address_text);
        title(says, &says_text);
        *self.asked.now.borrow_mut() = address;
        for (field, is) in [(to, is), (says, is && !says_text.is_empty())] {
            // SAFETY: the windows are this thread's.
            let _ = unsafe { ShowWindow(field, if is { SW_SHOWNA } else { SW_HIDE }) };
        }
    }

    /// What there is to say of it is in another language from now on. The address stays as it is, with what is selected of it.
    pub(super) fn reword_asked(&self) {
        let says = self.asked.now.borrow().as_ref().map(says_of);
        if let Some(says) = says {
            self.asked.high.take();
            title(self.asked.fields.get()[1], &says);
        }
    }

    /// How high the address and the rest are to be.
    pub(super) fn high_of_asked(&self, width: i32) -> [i32; 2] {
        let dpi = self.dpi.get();
        let (w, of, high) = self.asked.high.get();
        if (w, of) == (width, dpi) {
            return high;
        }
        let (fonts, now) = (self.fonts.borrow(), self.asked.now.borrow());
        let (Some(fonts), Some(address)) = (fonts.as_ref(), now.as_ref()) else {
            return [0; 2];
        };
        let row = height(*fonts.text);
        let w = place::asked_width(width, dpi);
        // As much as is seen of it.
        let to = text_of(self.asked.fields.get()[0]);
        let to = tall(*fonts.text, &to, w).clamp(row, LINES[0] * row);
        let says = tall(*fonts.text, &says_of(address), w).min(LINES[1] * row);
        self.asked.high.set((width, dpi, [to, says]));
        [to, says]
    }

    /// Puts all of it in its place.
    pub(super) fn put_asked(&self, layout: &Layout) {
        let dpi = self.dpi.get();
        let high = self.high_of_asked(layout.name.w);
        let parts = layout.asked(high[0], high[1], dpi);
        for (field, at) in self
            .asked
            .fields
            .get()
            .into_iter()
            .zip([parts.to, parts.says])
        {
            put(field, at);
            self.may_scroll(field, at);
        }
        let mut right = parts.buttons.x + parts.buttons.w;
        for button in BUTTONS.into_iter().rev() {
            if button == Button::Follow && !self.can_follow() {
                continue;
            }
            let w = self.width(self.label_of(button)) + units(28, dpi);
            right -= w;
            let at = Rect {
                x: right,
                w,
                ..parts.buttons
            };
            put(self.button(button), at);
            right -= units(8, dpi);
        }
    }

    /// Has a bar beside it if not all of it is seen.
    fn may_scroll(&self, field: HWND, at: Rect) {
        let fonts = self.fonts.borrow();
        let Some(fonts) = fonts.as_ref() else {
            return;
        };
        let is_more = tall(*fonts.text, &text_of(field), at.w) > at.h;
        // SAFETY: the window is this thread's.
        let _ = unsafe { ShowScrollBar(field, SB_VERT, is_more) };
    }

    pub(super) fn label_of(&self, button: Button) -> &'static str {
        match button {
            Button::Follow => tr!("打开", "Open"),
            Button::Address => tr!("复制网址", "Copy Link"),
            _ if self.can_follow() => tr!("取消", "Cancel"),
            _ => tr!("关闭", "Close"),
        }
    }

    pub(super) fn draw_asked(&self, to: HDC, layout: &Layout) {
        let (look, dpi, fonts) = (self.look.get(), self.dpi.get(), self.fonts.borrow());
        let (now, Some(fonts)) = (self.asked.now.borrow(), fonts.as_ref()) else {
            return;
        };
        let Some(address) = now.as_ref() else {
            return;
        };
        let high = self.high_of_asked(layout.name.w);
        let parts = layout.asked(high[0], high[1], dpi);
        paint(to, layout.ask, look.back, |dc| {
            line(dc, layout.ask.y, layout.ask.w, look.quiet);
            let title = title_of(address);
            let title = measured(*fonts.strong, |width| shorten(title, parts.title.w, width));
            write(dc, &title, parts.title, *fonts.strong, look.text);
            // SAFETY: only asks.
            let has_focus = unsafe { GetFocus() } == self.asked.fields.get()[0];
            let (thick, with) = if has_focus {
                (units(2, dpi), look.mark)
            } else {
                (1, look.quiet)
            };
            frame(dc, parts.frame, thick, with);
        });
    }

    /// All that the keys go through as long as it is there, in the order they do.
    pub(super) fn ring_of_asked(&self) -> Vec<HWND> {
        let fields = self.asked.fields.get().into_iter();
        fields.chain(BUTTONS.map(|b| self.button(b))).collect()
    }

    /// Selects all of the one the keys are at.
    pub fn select_asked(&self) {
        // SAFETY: the window is this thread's.
        unsafe {
            let focus = GetFocus();
            if self.asked.fields.get().contains(&focus) {
                SendMessageW(focus, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
            }
        }
    }

    /// Whether that place of the window is outside of it.
    pub(super) fn is_beside_asked(&self, at: POINT) -> bool {
        let ask = self.layout().ask;
        self.is_asking() && !(at.y >= ask.y && at.y < ask.y + ask.h)
    }

    pub(super) fn redraw_asked(&self) {
        self.redraw_part(self.layout().ask);
    }

    pub(super) fn dress_asked(&self) {
        self.asked.high.take();
        let theme = if self.look.get().dark && !self.look.get().contrast {
            w!("DarkMode_Explorer")
        } else {
            w!("Explorer")
        };
        for field in self.asked.fields.get() {
            // The bar beside it is Windows'.
            // SAFETY: the window is this thread's, if there is one, and the name is there as long as the process.
            let _ = unsafe { SetWindowTheme(field, theme, PCWSTR::null()) };
        }
    }
}
