//! The other processes of the tests: the reader, with a decoder that does what the file says; the one that opens a file; and
//! a window that is any other program's.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    match arguments.first().and_then(|a| a.to_str()) {
        Some("--read") => safe_read::worker::run(&[&does::Told]),
        Some("--open") => preview_window::open::run(&arguments[1..]),
        Some("--other") => other::run(arguments[1].to_str().unwrap()),
        Some("--hear") => hears::run(arguments[1].to_str().unwrap().parse().unwrap()),
        _ => {}
    }
}

/// A screen reader that writes down what it is told, a line each.
#[cfg(windows)]
mod hears {
    use std::io::Write;

    use windows::core::{implement, Ref, Result, BSTR};
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Accessibility::*;

    #[implement(IUIAutomationNotificationEventHandler)]
    struct Heard(i32);

    fn line(says: &str) {
        let mut to = std::io::stdout();
        let _ = writeln!(to, "{says}").and_then(|()| to.flush());
    }

    impl IUIAutomationNotificationEventHandler_Impl for Heard_Impl {
        fn HandleNotificationEvent(
            &self,
            sender: Ref<IUIAutomationElement>,
            _: NotificationKind,
            _: NotificationProcessing,
            says: &BSTR,
            _: &BSTR,
        ) -> Result<()> {
            // SAFETY: only asks.
            if sender.ok().and_then(|s| unsafe { s.CurrentProcessId() }) == Ok(self.0) {
                line(&String::from_utf16_lossy(says));
            }
            Ok(())
        }
    }

    /// Of this process, until this one is ended.
    pub fn run(process: i32) {
        // SAFETY: this thread has an apartment as long as it runs.
        let _client: IUIAutomation5 = unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let client: IUIAutomation5 =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).unwrap();
            let root = client.GetRootElement().unwrap();
            let heard: IUIAutomationNotificationEventHandler = Heard(process).into();
            client
                .AddNotificationEventHandler(&root, TreeScope_Subtree, None, &heard)
                .unwrap();
            client
        };
        line("hears");
        loop {
            std::thread::park();
        }
    }
}

#[cfg(windows)]
mod does {
    use std::time::Duration;

    use safe_read::kind::Format;
    use safe_read::worker::{Decoder, Extent, Input, Out, Problem};

    /// A file is a line of words: `wait=100` waits so many milliseconds, `fail` fails, `part` shows only a part of it, and any
    /// other is shown.
    pub struct Told;

    impl Decoder for Told {
        fn formats(&self) -> &'static [Format] {
            &Format::ALL
        }

        fn is_text(&self, _: &[u8], _: Option<&str>) -> bool {
            true
        }

        fn show(&self, input: &mut Input, out: &mut Out) -> Result<Extent, Problem> {
            let mut line = vec![0; input.size().min(4_096) as usize];
            let n = input.read_at(0, &mut line)?;
            let line = String::from_utf8_lossy(&line[..n]).into_owned();
            let (mut shown, mut extent) = (Vec::new(), Extent::Whole);
            for word in line.split_whitespace() {
                match word.split_once('=') {
                    Some(("wait", ms)) => {
                        std::thread::sleep(Duration::from_millis(ms.parse().unwrap()));
                    }
                    _ if word == "fail" => return Err(Problem::Damaged),
                    _ if word == "part" => extent = Extent::Part,
                    _ => shown.push(word),
                }
            }
            let shown = shown.join(" ");
            out.part(shown.as_bytes(), shown.len() as u64, Some(input.size()));
            Ok(extent)
        }
    }
}

#[cfg(windows)]
mod other {
    use windows::core::{w, HSTRING};
    use windows::Win32::Foundation::*;
    use windows::Win32::UI::Input::Ime::{ImmAssociateContext, HIMC};
    use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
    use windows::Win32::UI::WindowsAndMessaging::*;

    /// A window with a field in it, until it is closed.
    pub fn run(title: &str) {
        // SAFETY: the windows are this thread's, and the names outlive the calls.
        unsafe {
            let class = WNDCLASSW {
                lpfnWndProc: Some(procedure),
                lpszClassName: w!("PreviewTestOther"),
                ..WNDCLASSW::default()
            };
            RegisterClassW(&class);
            let title = HSTRING::from(title);
            let window = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class.lpszClassName,
                &title,
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                200,
                200,
                900,
                600,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_MULTILINE as u32);
            let field = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("EDIT"),
                None,
                style,
                0,
                0,
                900,
                600,
                Some(window),
                None,
                None,
                None,
            );
            let field = field.unwrap();
            SetWindowLongPtrW(window, GWLP_USERDATA, field.0 as isize);
            // The letters are to be there as they are typed.
            let _ = ImmAssociateContext(field, HIMC::default());
            // It may be in front already.
            let _ = SetFocus(Some(field));
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }

    extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        // SAFETY: as it came.
        unsafe {
            match message {
                WM_SETFOCUS => {
                    let field = GetWindowLongPtrW(window, GWLP_USERDATA);
                    let _ = SetFocus(Some(HWND(field as _)));
                }
                WM_DESTROY => PostQuitMessage(0),
                _ => return DefWindowProcW(window, message, w, l),
            }
            LRESULT(0)
        }
    }
}
