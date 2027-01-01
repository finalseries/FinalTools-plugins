//! The window beside the results of FinalTools. That program puts it where it is to be, as large as it likes, and shows it;
//! here it is only filled. The person goes on writing in the results meanwhile, so it never has the focus: all there is to do
//! in it is done with the mouse.

use super::*;

pub(super) const EXTRA: WINDOW_EX_STYLE = WINDOW_EX_STYLE(WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0);
pub(super) const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_POPUP.0 | WS_CLIPCHILDREN.0);
/// In units, until it is told another one: about as large as it is in the end, so that little is drawn twice.
pub(super) const SIZE: Size = Size { w: 460, h: 500 };

/// `缩小（-）` as `缩小`, and `Zoom Out (-)` as `Zoom Out`.
pub(super) fn without_keys(name: &str) -> String {
    // One language: only Chinese has these brackets, and nothing but keys is in them.
    let mut left = String::new();
    let mut rest = name;
    while let Some((before, after)) = rest.split_once('（') {
        let Some((_, behind)) = after.split_once('）') else {
            break;
        };
        left.push_str(before);
        rest = behind;
    }
    left += rest;

    // In English something else may be in brackets.
    let mut from = 0;
    while let Some(start) = left[from..].find(" (").map(|at| from + at) {
        let Some(end) = left[start..].find(')').map(|at| start + at) else {
            break;
        };
        if are_keys(&left[start + 2..end]) {
            left.replace_range(start..=end, "");
            from = start;
        } else {
            from = end;
        }
    }
    left
}

/// Whether nothing but keys is named there, such as `F11 or Esc`, `Ctrl+X` and `[ and ]`.
fn are_keys(what: &str) -> bool {
    const KEYS: [&str; 10] = [
        "Enter", "Esc", "Shift", "Ctrl", "Left", "Right", "Up", "Down", "Arrow", "Keys",
    ];
    let is_key = |word: &str| {
        let number = word.strip_prefix('F').map(str::parse::<u8>);
        word.chars().count() <= 1
            || KEYS.contains(&word)
            || matches!(word, "or" | "and")
            || matches!(number, Some(Ok(_)))
    };
    what.split([' ', '+']).all(is_key)
}

impl Pane {
    /// What is otherwise here than in the other windows. The inner one is as [`Pane::hear`] has it.
    pub(super) fn hear_bare(&self, message: u32, w: WPARAM, l: LPARAM) -> Option<Option<LRESULT>> {
        const DONE: Option<Option<LRESULT>> = Some(Some(LRESULT(0)));
        let window = self.window.get();
        match message {
            // Also for the windows in it, which ask this one.
            WM_MOUSEACTIVATE => Some(Some(LRESULT(MA_NOACTIVATE as isize))),
            WM_ACTIVATE | WM_SETFOCUS | WM_CLOSE => DONE,
            // It has no frame, and may be of any size.
            WM_NCCALCSIZE | WM_NCHITTEST | WM_GETMINMAXINFO => Some(None),
            // Where it is to be there FinalTools says.
            WM_DPICHANGED => {
                self.rescale();
                DONE
            }
            WM_WINDOWPOSCHANGING => {
                // SAFETY: for this message it points to such a structure.
                let how = unsafe { &*(l.0 as *const WINDOWPOS) };
                // SAFETY: only asks.
                let is_seen = unsafe { IsWindowVisible(window) }.as_bool();
                if how.flags.contains(SWP_SHOWWINDOW) && !is_seen {
                    self.hides.set(true);
                    set(window, DWMWA_CLOAK, 1);
                }
                Some(None)
            }
            WM_WINDOWPOSCHANGED => {
                // SAFETY: as it came. Its new size is heard of in this.
                unsafe { DefWindowProcW(window, message, w, l) };
                self.rescale();
                if self.hides.take() {
                    self.draw_now();
                    set(window, DWMWA_CLOAK, 0);
                }
                DONE
            }
            _ => None,
        }
    }

    /// It may be on a screen of another scale by now, also while nobody sees it.
    fn rescale(&self) {
        // SAFETY: only asks.
        let dpi = unsafe { GetDpiForWindow(self.window.get()) };
        if dpi != 0 && self.dpi.replace(dpi) != dpi {
            self.dress();
            self.label();
            self.arrange();
            self.redraw();
        }
    }

    /// The mouse on a button. Windows' own would take the focus.
    pub(super) fn hear_button(
        &self,
        window: HWND,
        button: Button,
        message: u32,
        l: LPARAM,
    ) -> Option<LRESULT> {
        const DONE: Option<LRESULT> = Some(LRESULT(0));
        let is_on = || {
            let (mut inside, at) = (RECT::default(), point(l));
            // SAFETY: only asks.
            let _ = unsafe { GetClientRect(window, &mut inside) };
            (0..inside.right).contains(&at.x) && (0..inside.bottom).contains(&at.y)
        };
        // SAFETY: the window is this thread's.
        unsafe {
            match message {
                WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                    self.keyboard.set(false);
                    SetCapture(window);
                }
                WM_MOUSEMOVE => {
                    self.set_hot(is_on().then_some(button));
                    track(window, TME_LEAVE);
                }
                WM_LBUTTONUP if GetCapture() == window => {
                    let _ = ReleaseCapture();
                    if is_on() {
                        told(Event::Press(self.id, button));
                    }
                }
                // As a screen reader presses it.
                BM_CLICK => told(Event::Press(self.id, button)),
                WM_LBUTTONUP | WM_CAPTURECHANGED => {}
                _ => return None,
            }
        }
        DONE
    }

    /// Has all there is be drawn, so that it is there as soon as somebody shows the window.
    pub fn be_drawn(&self) {
        // SAFETY: only asks.
        if unsafe { IsWindowVisible(self.window.get()) }.as_bool() {
            self.draw_now();
        } else {
            self.draw_content();
        }
    }

    /// Nobody sees it any more, and nothing of what was in it is left. It can be used again after [`Pane::prepare`].
    pub fn clear(&self) {
        // SAFETY: the windows are this thread's.
        unsafe {
            let _ = ShowWindow(self.window.get(), SW_HIDE);
            if IsChild(self.window.get(), GetCapture()).as_bool() {
                let _ = ReleaseCapture();
            }
        }
        self.set_hot(None);
        self.set_asked(None);
        self.reset_side();
        self.film.take();
        self.lose_side();
        self.body.take();
        self.canvas.take();
        self.message.take();
        self.notes.take();
        self.text.take();
        self.point_at(None);
        self.renew();
        self.label();
        title(self.content.get(), "");
        if let Some(reader) = self.reader.get() {
            reader.set(Vec::new());
            reader.read(None, String::new());
        }
    }
}

/// For what Windows has text in: with the mouse it would take the focus, to select some of it.
pub(super) extern "system" fn field_procedure(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    match message {
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_CONTEXTMENU => {
            LRESULT(0)
        }
        // SAFETY: as it came.
        _ => unsafe { DefSubclassProc(window, message, w, l) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body::{Area, Remark, Side, Slider};
    use crate::desk::BESIDE;
    use crate::look::{DARK, LIGHT};

    /// Something with everything around it that a content can have.
    struct All;

    impl Body for All {
        fn draw(&self, to: &Painter, area: Area) {
            to.fill(area, to.look.back);
        }

        fn says(&self) -> String {
            "所有".into()
        }

        fn buttons(&self) -> Vec<Own> {
            let own = |name: &str| Own {
                name: name.into(),
                sign: "1:1",
                on: false,
            };
            ["播放（P）", "搜索（Ctrl+F）", "速度（[ 和 ]）：1 倍"]
                .map(own)
                .into()
        }

        fn writes_for(&self, button: usize) -> bool {
            button == 1
        }

        fn sliders(&self) -> Vec<Slider> {
            let slider = |name| Slider {
                name,
                at: 1,
                most: 10,
                step: 1,
                says: String::new(),
                can: true,
            };
            ["进度", "音量"].map(slider).into()
        }

        fn line(&self) -> String {
            "第 1 行".into()
        }

        fn field(&self) -> Option<Field> {
            Some(Field {
                name: "页码",
                sign: "",
                text: "1".into(),
                says: String::new(),
                buttons: Vec::new(),
            })
        }

        fn lock(&self) -> Option<Lock> {
            Some(Lock {
                name: "密码",
                says: String::new(),
                most: 9,
                is_busy: false,
            })
        }

        fn side(&self) -> Option<Side> {
            Some(Side {
                name: "缩略图",
                liking: "side",
                width: 180,
                entry: 20.0,
                count: 3,
                now: Some(0),
                news: 0,
                not: None,
                calls: false,
            })
        }
    }

    fn full() -> Text {
        Text {
            name: "a.txt".into(),
            path: r"C:\a.txt".into(),
            notes: vec!["文件已更改，可以重新加载".into()],
            act: Some("重新加载"),
            reload: true,
            copy: true,
            open: true,
            ..Text::default()
        }
    }

    /// With all of that in it, where no screen is.
    fn pane() -> Rc<Pane> {
        // SAFETY: once is enough for the process, and the thread ends with the test.
        unsafe {
            use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
            use windows::Win32::UI::HiDpi::*;
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        register().unwrap();
        let pane = Pane::new(BESIDE, LIGHT, system::screen_at((0, 0))).unwrap();
        pane.prepare(&Tools::new().unwrap()).unwrap();
        pane.show(full(), Some(Box::new(All)));
        pane
    }

    /// As FinalTools does, from another process.
    fn place(pane: &Pane, w: i32, h: i32, shows: SET_WINDOW_POS_FLAGS) {
        let (window, how) = (pane.window.get(), SWP_NOACTIVATE | SWP_NOZORDER | shows);
        // SAFETY: the window is this thread's.
        unsafe { SetWindowPos(window, None, -9_000, -9_000, w, h, how) }.unwrap();
    }

    /// The names of the buttons that are there, and where these are.
    fn there(pane: &Pane) -> Vec<(String, Rect)> {
        let all = pane.buttons.borrow();
        let is = |h: HWND| {
            // SAFETY: only asks.
            unsafe { GetWindowLongPtrW(h, GWL_STYLE) as u32 & WS_VISIBLE.0 != 0 }
        };
        let there = all.iter().filter(|(_, h)| is(*h));
        there
            .map(|(_, h)| (text_of(*h), rect_in(*h, pane.window.get())))
            .collect()
    }

    fn pressed() -> Vec<Button> {
        let all = std::iter::from_fn(next);
        all.filter_map(|event| match event {
            Event::Press(_, button) => Some(button),
            _ => None,
        })
        .collect()
    }

    fn send(window: HWND, message: u32, x: i32, y: i32) -> isize {
        let at = LPARAM((x as u16 as u32 | (y as u16 as u32) << 16) as isize);
        // SAFETY: the window is this thread's, and the message has only a place with it.
        unsafe { SendMessageW(window, message, Some(WPARAM(0)), Some(at)).0 }
    }

    #[test]
    fn a_name_is_left_without_its_keys() {
        for (name, left) in [
            ("缩小（-）", "缩小"),
            ("静音（M）：已开启", "静音：已开启"),
            ("编码", "编码"),
            ("（a）b（c）", "b"),
            ("没有关（上", "没有关（上"),
            ("Zoom Out (-)", "Zoom Out"),
            ("Zoom In (+)", "Zoom In"),
            ("Mute (M): On", "Mute: On"),
            ("Exit Full Screen (F11 or Esc)", "Exit Full Screen"),
            ("Copy (Ctrl+C)", "Copy"),
            ("Speed ([ and ]): 1x", "Speed: 1x"),
            ("Encoding: GBK (guessed)", "Encoding: GBK (guessed)"),
            ("not closed (a", "not closed (a"),
        ] {
            assert_eq!(without_keys(name), left);
        }
    }

    #[test]
    fn it_is_bare_and_has_the_size_it_is_given() {
        let pane = pane();
        let window = pane.window.get();
        // SAFETY: only asks.
        let (style, extra, over) = unsafe {
            (
                GetWindowLongPtrW(window, GWL_STYLE) as u32,
                GetWindowLongPtrW(window, GWL_EXSTYLE) as u32,
                GetWindow(window, GW_OWNER),
            )
        };
        assert_eq!(style & (FRAME.0 | WS_SYSMENU.0 | WS_VISIBLE.0), 0);
        assert_ne!(extra & WS_EX_NOACTIVATE.0, 0);
        assert_ne!(extra & WS_EX_TOOLWINDOW.0, 0);
        assert_eq!(extra & WS_EX_APPWINDOW.0, 0);
        assert!(over.is_err(), "nobody owns it");
        let sizes = [(460, 500), (1_400, 900), (200, 120), (60, 30), (1, 1)];
        for (n, (w, h)) in sizes.into_iter().enumerate() {
            place(
                &pane,
                w,
                h,
                if n > 0 { SWP_SHOWWINDOW } else { SWP_NOREDRAW },
            );
            let at = pane.rect();
            assert_eq!((at.x, at.y, at.w, at.h), (-9_000, -9_000, w, h));
            assert_eq!(pane.inside(), Size { w, h }, "nothing is around it");
            assert!(!pane.hides.get());
            for (name, at) in there(&pane) {
                let is_in = at.w == 0 || at.x >= 0 && at.x + at.w <= w;
                assert!(is_in, "{name} at {at:?} of {w}");
            }
            for slider in pane.slides.windows.get() {
                let at = rect_in(slider, pane.window.get());
                assert!(at.h == 0 || at.y + at.h <= h, "{at:?} of {h}");
            }
            // Nothing in it says otherwise.
            pane.be_drawn();
            assert_eq!(pane.rect().size(), Size { w, h });
        }
        pane.set_look(DARK);
        assert_eq!(pane.rect().size(), Size { w: 1, h: 1 });
        send(window, WM_CLOSE, 0, 0);
        // SAFETY: only asks.
        assert!(unsafe { IsWindow(Some(window)) }.as_bool());
        pane.end();
    }

    #[test]
    fn only_what_belongs_to_the_content_is_around_it() {
        let pane = pane();
        let dpi = pane.dpi.get();
        place(&pane, units(460, dpi), units(500, dpi), SWP_NOREDRAW);
        let names = |pane: &Pane| there(pane).into_iter().map(|(name, _)| name);
        let small: Vec<_> = names(&pane).collect();
        assert_eq!(small, ["播放", "速度：1 倍", "重新加载"]);
        assert!(!pane.is_locked() && pane.field.borrow().is_none());
        assert_eq!(pane.layout().content.y, pane.layout().notes.h);
        // There is room for its list only here.
        place(&pane, units(700, dpi), units(500, dpi), SWP_NOREDRAW);
        assert!(names(&pane).any(|name| name.starts_with("缩略图")));
        assert!(pane.is_side_open());
        place(&pane, units(460, dpi), units(500, dpi), SWP_NOREDRAW);
        assert_eq!(names(&pane).collect::<Vec<_>>(), small);
        assert!(!pane.is_side_open());

        // What is to be said is where the content says something, and needs a row where there is none.
        let words = || Box::new(crate::body::Words::default());
        pane.show(Text::default(), Some(words()));
        assert_eq!(pane.layout().own.h, 0);
        pane.say(Some("没有复制成功".into()));
        assert!(pane.layout().own.h > 0);
        pane.say(None);
        assert_eq!(pane.layout().own.h, 0);
        pane.end();
    }

    #[test]
    fn the_mouse_does_all_and_the_focus_stays_where_it_is() {
        let pane = pane();
        place(&pane, 460, 500, SWP_SHOWWINDOW);
        let (window, content) = (pane.window.get(), pane.content.get());
        // SAFETY: only asks.
        let focus = || unsafe { (GetFocus(), GetActiveWindow()) };
        let none = (HWND::default(), HWND::default());
        assert_eq!(focus(), none);
        let (play, speed) = (pane.button(Button::Own(0)), pane.button(Button::Own(2)));
        let [to, says] = pane.asked.fields.get();
        for of in [window, content, play, pane.edit.get(), to, says] {
            // SAFETY: as Windows asks it for a click.
            let is = unsafe {
                let (root, how) = (WPARAM(window.0 as usize), LPARAM(HTCLIENT as isize));
                SendMessageW(of, WM_MOUSEACTIVATE, Some(root), Some(how)).0
            };
            assert_eq!(is, MA_NOACTIVATE as isize);
        }
        pressed();
        for button in [play, speed] {
            send(button, WM_LBUTTONDOWN, 3, 3);
            send(button, WM_LBUTTONUP, 3, 3);
        }
        // Let go of beside it, it is not pressed.
        send(play, WM_LBUTTONDOWN, 3, 3);
        send(play, WM_LBUTTONUP, -3, 3);
        send(play, BM_CLICK, 0, 0);
        assert_eq!(pressed(), [Button::Own(0), Button::Own(2), Button::Own(0)]);

        send(content, WM_LBUTTONDOWN, 9, 9);
        send(content, WM_MOUSEMOVE, 20, 9);
        send(content, WM_LBUTTONUP, 20, 9);
        let hands: Vec<_> = std::iter::from_fn(next)
            .filter_map(|event| match event {
                Event::Hand(_, hand) => Some(hand),
                _ => None,
            })
            .collect();
        assert!(matches!(
            hands[..],
            [Hand::Down(..), Hand::Move(..), Hand::Up]
        ));
        for slider in pane.slides.windows.get() {
            send(slider, WM_LBUTTONDOWN, 9, 9);
            send(slider, WM_LBUTTONUP, 9, 9);
        }
        let to_ask = crate::body::Address {
            to: "https://example.org".into(),
            says: vec![crate::body::Remark::Foreign],
            is_mail: false,
            not: None,
        };
        pane.ask(Some(to_ask));
        for field in [to, says] {
            for message in [WM_LBUTTONDOWN, WM_LBUTTONUP, WM_RBUTTONDOWN, WM_RBUTTONUP] {
                send(field, message, 3, 3);
            }
        }
        pane.focus_content();
        pane.focus_field();
        pane.focus_next(false);
        assert_eq!(focus(), none);
        pane.end();
    }

    #[test]
    fn it_is_empty_until_it_is_used_again() {
        let pane = pane();
        place(&pane, 460, 500, SWP_SHOWWINDOW);
        pane.clear();
        // SAFETY: only asks.
        assert!(!unsafe { IsWindowVisible(pane.window.get()) }.as_bool());
        assert!(pane.body.borrow().is_none() && pane.canvas.borrow().is_none());
        assert_eq!(
            (pane.says(), text_of(pane.window.get())),
            Default::default()
        );
        assert!(there(&pane).is_empty());
        pane.prepare(&Tools::new().unwrap()).unwrap();
        pane.show(full(), Some(Box::new(All)));
        assert!(pane.says().contains("所有"));
        assert_eq!(pane.rect().size(), Size { w: 460, h: 500 });
        pane.end();
    }

    #[test]
    fn all_around_the_content_is_in_english_too() {
        let pane = pane();
        lang::with(lang::Lang::En, || {
            pane.reword();
            for button in ALL {
                let own = matches!(button, Button::Own(_) | Button::Beside(_) | Button::Act);
                let asks = matches!(button, Button::Show | Button::Unlock | Button::Side);
                // The names those have are the content's.
                if !own && !asks {
                    let (name, label) = (pane.name_with_key(button), pane.label_of(button));
                    assert!(!lang::has_chinese(&name), "{name}");
                    assert!(!lang::has_chinese(label), "{label}");
                }
            }
            assert_eq!(pane.name_with_key(Button::Close), "Close (Esc)");
            assert_eq!(pane.name_of(Button::Close), "Close");
        });
    }

    #[test]
    fn what_is_asked_stays_and_is_said_in_another_language() {
        let pane = pane();
        let host = || "b.example".to_string();
        pane.ask(Some(crate::body::Address {
            to: "https://a@b.example".into(),
            says: vec![
                Remark::Host(host()),
                Remark::Login(host()),
                Remark::Foreign,
                Remark::Another,
            ],
            is_mail: false,
            not: None,
        }));
        let [to, says] = pane.asked.fields.get();
        let before = text_of(says);
        assert!(before.starts_with("网域：b.example\r\n注意：网址里带有用户名或密码"));
        // SAFETY: the window is this thread's.
        unsafe { SendMessageW(to, EM_SETSEL, Some(WPARAM(2)), Some(LPARAM(5))) };
        lang::with(lang::Lang::En, || {
            pane.reword();
            let after = text_of(says);
            assert!(after.starts_with("Domain: b.example\r\nCareful: This link contains"));
            assert!(!lang::has_chinese(&after), "{after}");
        });
        assert!(pane.is_asking());
        assert_eq!(text_of(to), "https://a@b.example");
        // SAFETY: as above.
        let picked =
            unsafe { SendMessageW(to, windows::Win32::UI::Controls::EM_GETSEL, None, None) };
        assert_eq!(picked.0, 5 << 16 | 2, "what is selected");
        pane.reword();
        assert_eq!(text_of(says), before, "and back");
    }
}
