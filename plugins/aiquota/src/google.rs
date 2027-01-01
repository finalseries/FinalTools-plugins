//! Gemini's own page of what is left, in Edge's WebView2 that every Windows 11 has. The person signs in there once, in a window
//! that stands in FinalTools' panel, and the browser keeps that in the account's folder. What is taken from the page is its
//! answer, how it asked for it, and its cookies, with which the plug-in asks the same alone from then on ([`crate::ask`]): a
//! browser takes seconds and the memory of one. It is opened again, where nobody sees it, once that does not work any more.

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

use lang::{tr, trf, Lang};
use serde::{Deserialize, Serialize};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    take_pwstr, wait_with_pump, AcceleratorKeyPressedEventHandler, CoreWebView2EnvironmentOptions,
    CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
    ExecuteScriptCompletedHandler, GetCookiesCompletedHandler, NewWindowRequestedEventHandler,
    SourceChangedEventHandler, WebResourceResponseReceivedEventHandler,
    WebResourceResponseViewGetContentCompletedHandler,
};
use windows062::core::{w, Error, Interface, Result, HSTRING, PCWSTR, PWSTR};
use windows062::Win32::Foundation::{COLORREF, E_FAIL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows062::Win32::Graphics::Gdi::*;
use windows062::Win32::System::Com::{
    CoInitializeEx, CoUninitialize, IStream, COINIT_APARTMENTTHREADED,
};
use windows062::Win32::System::LibraryLoader::GetModuleHandleW;
use windows062::Win32::UI::HiDpi::{
    GetDpiForSystem, GetDpiForWindow, SetThreadDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows062::Win32::UI::WindowsAndMessaging::*;

/// Where it goes on. Not constants, for the tests.
#[derive(Clone, Debug)]
pub struct Site {
    /// Google's own page, which leads to the one that says what is left. At once where the browser knows the person.
    pub begins: String,
    /// What each address of that page begins with. Only it is told the cookies.
    pub own: String,
}

impl Default for Site {
    fn default() -> Site {
        Site {
            begins: SIGN_IN.into(),
            own: "https://gemini.google.com/".into(),
        }
    }
}

const SIGN_IN: &str =
    "https://accounts.google.com/ServiceLogin?continue=https%3A%2F%2Fgemini.google.com%2Fusage";
/// How the page asks. The answer to one of these says what is left.
const ASKS: &str = "/executeQuery?";
const TELLS: &[u8] = b"getUsageInfo";
/// The cookie of somebody who is signed in.
const SOMEBODY: &str = "__Secure-1PSID";

/// How long the person has to sign in, and the page nobody sees to answer.
const SIGNING: Duration = Duration::from_secs(15 * 60);
const LOOKING: Duration = Duration::from_secs(25);
/// Once the page is there: how long it has to ask what is left, and to say who is signed in.
const ANSWERS: Duration = Duration::from_secs(12);
const NAMES: Duration = Duration::from_secs(4);
/// How long after the page was asked that it is asked again.
const OFTEN: Duration = Duration::from_millis(300);
/// Bytes of an answer.
const MOST: usize = 1 << 20;
const ESCAPE: u32 = 0x1b;
/// The line over the page, in logical units: who asks for the password, and a way out.
const HEAD: i32 = 40;
fn way_out() -> i32 {
    match lang::current() {
        Lang::Zh => 88,
        Lang::En => 124,
    }
}
/// The panel is lower than a page of Google's, whose button to go on would be out of sight.
const ZOOM: f64 = 0.8;

/// Who is signed in, where the page has it: in what it was made with, or on the button of their picture.
const WHO: &str = r#"(() => {
  const mail = (text) => (String(text || '').match(/[^\s()<>"':,]+@[^\s()<>"':,]+\.[^\s()<>"':,]+/) || [])[0];
  const button = document.querySelector('a[href^="https://accounts.google.com/SignOutOptions"]');
  return mail((window.WIZ_global_data || {}).oPEP7c) || mail(button && button.getAttribute('aria-label')) || null;
})()"#;

/// What the page had.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Found {
    /// The site's cookies, each with its name.
    pub cookies: Vec<(String, String)>,
    pub mail: Option<String>,
    /// The address it asked at, if it can be asked at again.
    pub url: Option<String>,
    #[serde(skip)]
    pub answer: Option<Vec<u8>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missed {
    /// Google asks who it is.
    Nobody,
    Late,
    /// The person gave it up.
    Stopped,
    /// There is no such browser, or it broke.
    NoWeb,
}

/// The window the person signs in with, for FinalTools' panel, and how high it is to be there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Page {
    pub window: u64,
    pub height: u32,
}

impl Page {
    /// Has the line over it, and its title, say what they say in the language there is now.
    pub fn language(self) {
        let window = HWND(self.window as usize as *mut _);
        // SAFETY: a message that only the window's own thread acts on, and that is not waited for. To a window that is gone
        // it fails.
        let _ = unsafe { PostMessageW(Some(window), AGAIN, WPARAM(0), LPARAM(0)) };
    }
}

/// How the page is shown, for the person to sign in.
#[derive(Clone, Copy)]
pub struct Show<'a> {
    pub dark: bool,
    /// Is told of its window once there is one, and with None before that goes.
    pub page: &'a dyn Fn(Option<Page>),
}

/// One browser at a time: two cannot have the same folder, and each is a large one.
static ONE: Mutex<()> = Mutex::new(());

/// Waits for the other to end. Not for long: it may be the person's, who takes minutes.
fn alone(stop: &AtomicBool) -> std::result::Result<MutexGuard<'static, ()>, Missed> {
    let until = Instant::now() + LOOKING;
    loop {
        match ONE.try_lock() {
            Ok(one) => return Ok(one),
            Err(TryLockError::Poisoned(one)) => return Ok(one.into_inner()),
            Err(TryLockError::WouldBlock) if stop.load(Ordering::Relaxed) => {
                return Err(Missed::Stopped);
            }
            Err(TryLockError::WouldBlock) if Instant::now() > until => return Err(Missed::Late),
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

/// Lets the person sign in, until `stop`.
pub fn sign_in(
    site: &Site,
    folder: &Path,
    stop: &AtomicBool,
    show: Show,
) -> std::result::Result<Found, Missed> {
    let _one = alone(stop)?;
    with_com(|| visits(site, folder, Some(show), stop))
}

/// Looks at the page where nobody sees it, as who signed in there.
pub fn look(site: &Site, folder: &Path) -> std::result::Result<Found, Missed> {
    let stop = AtomicBool::new(false);
    let _one = alone(&stop)?;
    with_com(|| visits(site, folder, None, &stop))
}

fn with_com<T>(
    work: impl FnOnce() -> Result<std::result::Result<T, Missed>>,
) -> std::result::Result<T, Missed> {
    // SAFETY: no pointers; undone below on the same thread, once all that was made with it is gone.
    let here = unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok()
    };
    let done = work().unwrap_or(Err(Missed::NoWeb));
    if here {
        // SAFETY: as above.
        unsafe { CoUninitialize() };
    }
    done
}

/// What came so far. The browser hands it over on the thread that waits for it.
#[derive(Default)]
struct Came {
    found: RefCell<Found>,
    /// Google wants a name or a password.
    asks: Cell<bool>,
    /// When the site's page was there, with somebody signed in.
    there: Cell<Option<Instant>>,
    answered: Cell<Option<Instant>>,
    /// When the page was asked who it is about.
    asked: Cell<Option<Instant>>,
}

fn visits(
    site: &Site,
    folder: &Path,
    show: Option<Show>,
    stop: &AtomicBool,
) -> Result<std::result::Result<Found, Missed>> {
    let until = Instant::now() + if show.is_some() { SIGNING } else { LOOKING };
    STATE.with(|s| s.replace(Shown::default()));
    let window = match show {
        Some(show) => own_window(show.dark)?,
        None => unseen()?,
    };
    let browser = Browser::open(folder, window)?;
    let came = Rc::new(Came::default());
    browser.hears(site, &came)?;
    if let Some(show) = show {
        // SAFETY: called on the browser's thread.
        unsafe { browser.controller.SetZoomFactor(ZOOM)? };
        browser.looks(show.dark);
        STATE.with(|s| s.borrow_mut().controller = Some(browser.controller.clone()));
        fit(window);
        (show.page)(Some(Page {
            window: window.0 as usize as u64,
            height: 560,
        }));
    } else {
        browser.quiet()?;
    }
    let _ticks = Ticks::start();
    // Its place in the panel is given up however this ends.
    let _place = show.map(Place);
    browser.go(&site.begins)?;
    let done = loop {
        if !pump() || stop.load(Ordering::Relaxed) || STATE.with(|s| s.borrow().over) {
            // Before the panel hears that the page goes, which it would take for a sign-in that is done.
            stop.store(true, Ordering::Relaxed);
            break Err(Missed::Stopped);
        }
        if show.is_none() && came.asks.get() {
            break Err(Missed::Nobody);
        }
        if came.is_all() {
            break Ok(came.found.take());
        }
        if Instant::now() > until {
            break Err(Missed::Late);
        }
        if came.there.get().is_some() {
            browser.asks_who(&came);
        }
    };
    Ok(done)
}

/// Wakes the thread every now and then, to look whether to go on.
struct Ticks(usize);

impl Ticks {
    fn start() -> Ticks {
        // SAFETY: no function and no window: it is a message for this thread.
        Ticks(unsafe { SetTimer(None, 0, 200, None) })
    }
}

impl Drop for Ticks {
    fn drop(&mut self) {
        // SAFETY: the timer is this thread's, and goes once.
        let _ = unsafe { KillTimer(None, self.0) };
    }
}

/// The window's place in the panel, which goes before the window does.
struct Place<'a>(Show<'a>);

impl Drop for Place<'_> {
    fn drop(&mut self) {
        (self.0.page)(None);
    }
}

impl Came {
    /// The answer, and who it is about. The page may have neither, but there is no more to wait for then.
    fn is_all(&self) -> bool {
        let Some(there) = self.there.get() else {
            return false;
        };
        let named = self.found.borrow().mail.is_some();
        match self.answered.get() {
            Some(at) => named || at.max(there).elapsed() > NAMES,
            None => there.elapsed() > ANSWERS,
        }
    }
}

/// The next message, once there is one. False at the end of all.
fn pump() -> bool {
    let mut message = MSG::default();
    // SAFETY: `message` outlives the calls.
    unsafe {
        if GetMessageW(&mut message, None, 0, 0).0 <= 0 {
            return false;
        }
        let _ = TranslateMessage(&message);
        DispatchMessageW(&message);
    }
    true
}

/// A browser in a window. Both go when it is dropped.
struct Browser {
    window: HWND,
    controller: ICoreWebView2Controller,
    view: ICoreWebView2,
}

impl Drop for Browser {
    fn drop(&mut self) {
        // The window knows the controller too, which has to go before COM does.
        STATE.with(|s| s.replace(Shown::default()));
        // SAFETY: both are of this thread, and nothing uses them after this.
        unsafe {
            let _ = self.controller.Close();
            let _ = DestroyWindow(self.window);
        }
    }
}

impl Browser {
    /// In this window, which is this one's from here on.
    fn open(folder: &Path, window: HWND) -> Result<Browser> {
        let made = Browser::within(folder, window);
        if made.is_err() {
            // SAFETY: it is of this thread, and nothing else knows it.
            let _ = unsafe { DestroyWindow(window) };
        }
        made
    }

    fn within(folder: &Path, window: HWND) -> Result<Browser> {
        let wrong = |_| Error::from_hresult(E_FAIL);
        // SAFETY: the calls are made on one thread, which hands out its messages meanwhile; what is given to them outlives
        // them or is counted by them.
        unsafe {
            let options = CoreWebView2EnvironmentOptions::default();
            // The page rests while it takes itself for hidden.
            options.set_additional_browser_arguments(
                "--disable-features=CalculateNativeWinOcclusion".into(),
            );
            let options: ICoreWebView2EnvironmentOptions = options.into();
            let (say, made) = channel();
            let done = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
                move |wrong, made| {
                    let _ = say.send(wrong.map(|()| made));
                    Ok(())
                },
            ));
            let folder = HSTRING::from(folder);
            CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &folder, &options, &done)?;
            let environment = wait_with_pump(made).map_err(wrong)??;
            let environment = environment.ok_or_else(Error::empty)?;
            let (say, made) = channel();
            let done = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
                move |wrong, made| {
                    let _ = say.send(wrong.map(|()| made));
                    Ok(())
                },
            ));
            environment.CreateCoreWebView2Controller(window, &done)?;
            let controller = wait_with_pump(made).map_err(wrong)??;
            let controller = controller.ok_or_else(Error::empty)?;
            let mut all = RECT::default();
            GetClientRect(window, &mut all)?;
            controller.SetBounds(all)?;
            let view = controller.CoreWebView2()?;
            Ok(Browser {
                window,
                controller,
                view,
            })
        }
    }

    fn go(&self, to: &str) -> Result<()> {
        // SAFETY: called on the browser's thread, and the text outlives the call.
        unsafe { self.view.Navigate(&HSTRING::from(to)) }
    }

    /// As FinalTools does. An old browser cannot, and looks as Windows does.
    fn looks(&self, dark: bool) {
        let scheme = if dark {
            COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK
        } else {
            COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT
        };
        // SAFETY: called on the browser's thread.
        let _ = unsafe {
            let view = self.view.cast::<ICoreWebView2_13>();
            view.and_then(|v| v.Profile()?.SetPreferredColorScheme(scheme))
        };
    }

    /// Nobody sees it, so it is not to ask anybody, open anything or be heard.
    fn quiet(&self) -> Result<()> {
        let no = NewWindowRequestedEventHandler::create(Box::new(|_, about| {
            // SAFETY: called on the browser's thread.
            about.map_or(Ok(()), |about| unsafe { about.SetHandled(true) })
        }));
        let mut token = 0;
        // SAFETY: as above.
        unsafe {
            let settings = self.view.Settings()?;
            settings.SetAreDefaultScriptDialogsEnabled(false)?;
            self.view.cast::<ICoreWebView2_8>()?.SetIsMuted(true)?;
            self.view.add_NewWindowRequested(&no, &mut token)
        }
    }

    /// Where the page is by now, what it asked and was told, and Escape in it.
    fn hears(&self, site: &Site, came: &Rc<Came>) -> Result<()> {
        // SAFETY: called on the browser's thread.
        let cookies = unsafe { self.view.cast::<ICoreWebView2_2>()?.CookieManager()? };
        let (own, all) = (came.clone(), cookies.clone());
        let page = site.own.clone();
        let window = self.window;
        let moved = SourceChangedEventHandler::create(Box::new(move |view, _| {
            let Some(view) = view else { return Ok(()) };
            let place = place(&view)?;
            STATE.with(|s| s.borrow_mut().host = host(&place).into());
            // SAFETY: no pointers but to what is there, on the window's thread.
            let _ = unsafe { InvalidateRect(Some(window), None, true) };
            if asks_the_person(&place) {
                own.asks.set(true);
            }
            if place.starts_with(&page) && own.there.get().is_none() {
                take_cookies(&all, &page, &own)?;
            }
            Ok(())
        }));
        let (own, page) = (came.clone(), site.own.clone());
        let answers = WebResourceResponseReceivedEventHandler::create(Box::new(move |_, about| {
            let Some(about) = about else { return Ok(()) };
            // SAFETY: called on the browser's thread; the texts are freed by whoever takes them.
            unsafe {
                let request = about.Request()?;
                let (mut url, mut verb) = (PWSTR::null(), PWSTR::null());
                request.Uri(&mut url)?;
                let url = take_pwstr(url);
                request.Method(&mut verb)?;
                let gets = take_pwstr(verb) == "GET";
                if !(url.starts_with(&page) && url.contains(ASKS)) {
                    return Ok(());
                }
                let (own, cookies, page) = (own.clone(), cookies.clone(), page.clone());
                let read = WebResourceResponseViewGetContentCompletedHandler::create(Box::new(
                    move |_, stream| {
                        let Some(answer) = stream.and_then(|s| read(&s)) else {
                            return Ok(());
                        };
                        if answer.windows(TELLS.len()).any(|w| w == TELLS) {
                            {
                                let mut found = own.found.borrow_mut();
                                found.url = gets.then_some(url);
                                found.answer = Some(answer);
                            }
                            own.answered.set(Some(Instant::now()));
                            // They may be others by now.
                            take_cookies(&cookies, &page, &own)?;
                        }
                        Ok(())
                    },
                ));
                about.Response()?.GetContent(&read)
            }
        }));
        let escape = AcceleratorKeyPressedEventHandler::create(Box::new(|_, about| {
            let Some(about) = about else { return Ok(()) };
            let (mut kind, mut key) = (COREWEBVIEW2_KEY_EVENT_KIND::default(), 0);
            // SAFETY: called on the window's thread, and the places outlive the calls.
            unsafe {
                about.KeyEventKind(&mut kind)?;
                about.VirtualKey(&mut key)?;
            }
            if kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN && key == ESCAPE {
                STATE.with(|s| s.borrow_mut().over = true);
            }
            Ok(())
        }));
        let mut token = 0;
        // SAFETY: called on the browser's thread with a place that outlives the calls.
        unsafe {
            self.view.add_SourceChanged(&moved, &mut token)?;
            self.view
                .cast::<ICoreWebView2_2>()?
                .add_WebResourceResponseReceived(&answers, &mut token)?;
            self.controller
                .add_AcceleratorKeyPressed(&escape, &mut token)
        }
    }

    fn asks_who(&self, came: &Rc<Came>) {
        // An answer is a message, after which this would be asked at once again.
        let just = came.asked.get().is_some_and(|at| at.elapsed() < OFTEN);
        if just || came.found.borrow().mail.is_some() {
            return;
        }
        came.asked.set(Some(Instant::now()));
        let own = came.clone();
        let done = ExecuteScriptCompletedHandler::create(Box::new(move |_, said: String| {
            if let Ok(Some(mail)) = serde_json::from_str::<Option<String>>(&said) {
                own.found.borrow_mut().mail = Some(mail);
            }
            Ok(())
        }));
        // SAFETY: called on the browser's thread, and the text outlives the call.
        let _ = unsafe { self.view.ExecuteScript(&HSTRING::from(WHO), &done) };
    }
}

/// The site's cookies, if they are somebody's: then the page is there.
fn take_cookies(cookies: &ICoreWebView2CookieManager, page: &str, came: &Rc<Came>) -> Result<()> {
    let own = came.clone();
    let read = GetCookiesCompletedHandler::create(Box::new(move |_, all| {
        let all = all.map_or(Ok(vec![]), |all| pairs(&all))?;
        if all.iter().any(|(name, _)| name == SOMEBODY) {
            own.found.borrow_mut().cookies = all;
            if own.there.get().is_none() {
                own.there.set(Some(Instant::now()));
            }
        }
        Ok(())
    }));
    // SAFETY: called on the browser's thread, and the text outlives the call.
    unsafe { cookies.GetCookies(&HSTRING::from(page), &read) }
}

fn pairs(all: &ICoreWebView2CookieList) -> Result<Vec<(String, String)>> {
    let mut count = 0;
    // SAFETY: called on the browser's thread; the texts are freed by whoever takes them.
    unsafe {
        all.Count(&mut count)?;
        let pair = |n| {
            let cookie = all.GetValueAtIndex(n)?;
            let (mut name, mut value) = (PWSTR::null(), PWSTR::null());
            cookie.Name(&mut name)?;
            let name = take_pwstr(name);
            cookie.Value(&mut value)?;
            Ok((name, take_pwstr(value)))
        };
        (0..count).map(pair).collect()
    }
}

/// All of it, unless it is longer than any answer.
fn read(stream: &IStream) -> Option<Vec<u8>> {
    let (mut all, mut part) = (Vec::new(), vec![0u8; 16 << 10]);
    loop {
        let mut came = 0;
        // SAFETY: the places outlive the call, which is told the length.
        let read =
            unsafe { stream.Read(part.as_mut_ptr().cast(), part.len() as u32, Some(&mut came)) };
        if read.is_err() || all.len() > MOST {
            return None;
        }
        if came == 0 {
            return Some(all);
        }
        all.extend_from_slice(&part[..came as usize]);
    }
}

/// The address of its page.
fn place(view: &ICoreWebView2) -> Result<String> {
    let mut place = PWSTR::null();
    // SAFETY: called on the browser's thread; the text is freed by whoever takes it.
    unsafe {
        view.Source(&mut place)?;
        Ok(take_pwstr(place))
    }
}

/// `accounts.google.com` of its address.
fn host(address: &str) -> &str {
    let rest = address.split_once("://").map_or("", |a| a.1);
    rest.split(['/', '?', '#']).next().unwrap_or_default()
}

/// Google's page wants a name, a password or a choice, and leads nowhere by itself.
fn asks_the_person(address: &str) -> bool {
    let page = address.split(['?', '#']).next().unwrap_or_default();
    host(address) == "accounts.google.com" && page.contains("/signin/")
}

/// Shown, and far from every screen: the page loads nothing while it takes itself for hidden.
fn unseen() -> Result<HWND> {
    let style = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
    // SAFETY: a class that Windows has; no pointers that outlive the call.
    unsafe {
        let scale = |n: i32| n * GetDpiForSystem() as i32 / 96;
        let (wide, high) = (scale(1000), scale(800));
        let (class, none) = (w!("STATIC"), w!(""));
        let window = CreateWindowExW(
            style, class, none, WS_POPUP, -32000, -32000, wide, high, None, None, None, None,
        )?;
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        Ok(window)
    }
}

/// What the window the person sees knows. It is the only one of its thread.
#[derive(Default)]
struct Shown {
    controller: Option<ICoreWebView2Controller>,
    dark: bool,
    /// Whose page it is, which who is asked for a password should see.
    host: String,
    /// The person gave it up.
    over: bool,
}

thread_local! {
    static STATE: RefCell<Shown> = RefCell::default();
}

fn title() -> HSTRING {
    tr!("登录 Google", "Sign In to Google").into()
}

/// As FinalTools' panel wants it: hidden, without a frame, and in no other. Unlike what else stands there it can have the
/// keyboard, for the person types into it.
fn own_window(dark: bool) -> Result<HWND> {
    STATE.with(|s| s.borrow_mut().dark = dark);
    // SAFETY: the class lives as long as the process, and is registered once: the second time fails, and it is there. The
    // texts are constants.
    unsafe {
        let module = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(does),
            hInstance: module,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: w!("FinalToolsGeminiSignIn"),
            ..WNDCLASSW::default()
        };
        RegisterClassW(&class);
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class.lpszClassName,
            &title(),
            WS_POPUP | WS_CLIPCHILDREN,
            0,
            0,
            640,
            560,
            None,
            None,
            Some(module),
            None,
        )
    }
}

fn scaled(window: HWND, n: i32) -> i32 {
    // SAFETY: a plain query.
    n * (unsafe { GetDpiForWindow(window) }.max(96)) as i32 / 96
}

/// The page fills the window under the line.
fn fit(window: HWND) {
    // Not while it is told of something in the middle of a change to it.
    let own = STATE.with(|s| s.try_borrow().ok().and_then(|s| s.controller.clone()));
    let Some(controller) = own else { return };
    let mut all = RECT::default();
    // SAFETY: both are of this thread, and `all` outlives the calls.
    unsafe {
        let _ = GetClientRect(window, &mut all);
        all.top = scaled(window, HEAD).min(all.bottom);
        let _ = controller.SetBounds(all);
    }
}

extern "system" fn does(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let way_out = |x: i32, y: i32| {
        let mut all = RECT::default();
        // SAFETY: `all` outlives the call.
        let _ = unsafe { GetClientRect(window, &mut all) };
        x >= all.right - scaled(window, way_out()) && y < scaled(window, HEAD)
    };
    match message {
        WM_SIZE | WM_DPICHANGED => {
            fit(window);
            return LRESULT(0);
        }
        // It is there to be typed into, each time it is shown. FinalTools places it at once, which is no WM_SHOWWINDOW.
        WM_WINDOWPOSCHANGED => {
            // SAFETY: the message brings a valid pointer to it; and a message to this thread's own window.
            unsafe {
                if (*(l.0 as *const WINDOWPOS)).flags.contains(SWP_SHOWWINDOW) {
                    let _ = PostMessageW(Some(window), FRONT, WPARAM(0), LPARAM(0));
                }
            }
        }
        FRONT => {
            // The page takes itself for hidden, and is not drawn, since the window was when it was made.
            let own = STATE.with(|s| s.try_borrow().ok().and_then(|s| s.controller.clone()));
            // SAFETY: the window and the browser are this thread's.
            unsafe {
                if let Some(controller) = own {
                    let _ = controller.SetIsVisible(false);
                    let _ = controller.SetIsVisible(true);
                }
                let _ = SetForegroundWindow(window);
            }
        }
        AGAIN => {
            // SAFETY: the window is this thread's.
            unsafe {
                let _ = SetWindowTextW(window, &title());
                let _ = InvalidateRect(Some(window), None, true);
            }
            return LRESULT(0);
        }
        WM_SETFOCUS => {
            let own = STATE.with(|s| s.try_borrow().ok().and_then(|s| s.controller.clone()));
            if let Some(controller) = own {
                // SAFETY: called on the browser's thread.
                let _ =
                    unsafe { controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC) };
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP if way_out(l.0 as i16 as i32, (l.0 >> 16) as i16 as i32) => {
            STATE.with(|s| s.borrow_mut().over = true);
        }
        WM_SETCURSOR => {
            let mut at = POINT::default();
            // SAFETY: `at` outlives the calls; the cursor is Windows' own.
            unsafe {
                if GetCursorPos(&mut at).is_ok()
                    && ScreenToClient(window, &mut at).as_bool()
                    && way_out(at.x, at.y)
                {
                    if let Ok(hand) = LoadCursorW(None, IDC_HAND) {
                        SetCursor(Some(hand));
                        return LRESULT(1);
                    }
                }
            }
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            paint(window);
            return LRESULT(0);
        }
        // It goes with the browser in it, once this is read.
        WM_CLOSE => {
            STATE.with(|s| s.borrow_mut().over = true);
            return LRESULT(0);
        }
        _ => {}
    }
    // SAFETY: what Windows gave is given on as it is.
    unsafe { DefWindowProcW(window, message, w, l) }
}

const FRONT: u32 = WM_APP + 1;
/// The language is another one.
const AGAIN: u32 = WM_APP + 2;

/// The line over the page: whose it is at the left, the way out at the right.
fn paint(window: HWND) {
    let (dark, host) = STATE.with(|s| {
        let s = s.try_borrow().ok();
        s.map_or((false, String::new()), |s| (s.dark, s.host.clone()))
    });
    let (ground, ink, faint) = if dark {
        (0x001e1e1e, 0x00f0f0f0, 0x00a8a8a8)
    } else {
        (0x00ffffff, 0x00202020, 0x00606060)
    };
    let mut about = PAINTSTRUCT::default();
    let mut all = RECT::default();
    // SAFETY: all of it is this thread's, and what is made here is let go here, once it is not chosen any more.
    unsafe {
        let _ = GetClientRect(window, &mut all);
        let on = BeginPaint(window, &mut about);
        let brush = CreateSolidBrush(COLORREF(ground));
        FillRect(on, &all, brush);
        let _ = DeleteObject(brush.into());
        let font = CreateFontW(
            -scaled(window, 13),
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            0,
            w!("Microsoft YaHei UI"),
        );
        let before = SelectObject(on, font.into());
        SetBkMode(on, TRANSPARENT);
        let line = RECT {
            left: scaled(window, 16),
            top: 0,
            right: all.right - scaled(window, 16),
            bottom: scaled(window, HEAD),
        };
        let say = |text: &str, colour: u32, how: DRAW_TEXT_FORMAT| {
            SetTextColor(on, COLORREF(colour));
            let mut text: Vec<u16> = text.encode_utf16().collect();
            let (mut line, how) = (line, how | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);
            DrawTextW(on, &mut text, &mut line, how);
        };
        let whose = match host.as_str() {
            "" => tr!("正在打开 Google 登录页……", "Opening Google’s sign-in page…").into(),
            host => trf!(
                "登录 Google，用来查 Gemini 的额度 · {host}",
                "Sign in to Google to check your Gemini usage · {host}"
            ),
        };
        say(&whose, faint, DT_LEFT);
        say(tr!("取消登录", "Cancel Sign-In"), ink, DT_RIGHT);
        SelectObject(on, before);
        let _ = DeleteObject(font.into());
        let _ = EndPaint(window, &about);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    /// It is never shown: only FinalTools' panel does that.
    #[test]
    fn the_windows_title_follows_the_language() {
        let window = own_window(false).unwrap();
        let page = Page {
            window: window.0 as usize as u64,
            height: 560,
        };
        let title = || {
            let mut text = [0; 64];
            page.language();
            pump();
            // SAFETY: the window is this thread's.
            let length = unsafe { GetWindowTextW(window, &mut text) };
            String::from_utf16_lossy(&text[..length as usize])
        };
        assert_eq!(title(), "登录 Google");
        assert_eq!(lang::with(Lang::En, title), "Sign In to Google");
        // SAFETY: as above, and nothing has it any more.
        unsafe { DestroyWindow(window) }.unwrap();
    }

    #[test]
    fn a_page_that_asks_the_person_is_known() {
        let asks = "https://accounts.google.com/v3/signin/identifier?continue=x";
        assert!(asks_the_person(asks) && host(asks) == "accounts.google.com");
        for no in [
            SIGN_IN,
            "https://gemini.google.com/usage",
            "https://example.com/signin/",
            "https://accounts.google.com/CheckCookie?continue=https://a/signin/x",
            "",
        ] {
            assert!(!asks_the_person(no), "{no}");
        }
    }

    /// A site of this computer in place of Google's: who begins there is signed in, and its page asks what is left.
    fn site() -> Site {
        let door = TcpListener::bind("127.0.0.1:0").unwrap();
        let own = format!("http://{}/", door.local_addr().unwrap());
        std::thread::spawn(move || {
            for line in door.incoming() {
                let Ok(mut line) = line else { return };
                std::thread::spawn(move || {
                    let mut asked = String::new();
                    let mut lines = BufReader::new(line.try_clone().unwrap());
                    while !asked.ends_with("\r\n\r\n") {
                        if lines.read_line(&mut asked).unwrap_or(0) == 0 {
                            return;
                        }
                    }
                    let path = asked.split(' ').nth(1).unwrap_or_default();
                    let (head, body) = match path {
                        "/begins" => (
                            "302 Found\r\nLocation: /usage\r\nSet-Cookie: __Secure-1PSID=one; Secure; Path=/; Max-Age=9999",
                            "",
                        ),
                        "/nobody" => ("200 OK\r\nContent-Type: text/html", "nobody"),
                        "/usage" => (
                            "200 OK\r\nContent-Type: text/html",
                            r#"<script>window.WIZ_global_data = {oPEP7c: 'a@example.com'};
                            fetch('/x/executeQuery?q=other').then(() => fetch('/x/executeQuery?q=usage'))</script>"#,
                        ),
                        "/x/executeQuery?q=usage" => (
                            "200 OK\r\nSet-Cookie: later=two; Path=/",
                            r#"[{"data":{"getUsageInfo":1}}]"#,
                        ),
                        _ => ("200 OK", "[]"),
                    };
                    let length = body.len();
                    let _ = write!(
                        line,
                        "HTTP/1.1 {head}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
                    );
                });
            }
        });
        Site {
            begins: format!("{own}begins"),
            own,
        }
    }

    /// Windows' real browser, where nobody sees it.
    #[test]
    #[ignore = "starts Edge's WebView2, which a computer that builds may not have"]
    fn the_page_is_heard_and_the_browser_remembers() {
        let folder = Folder::new();
        let web = folder.0.join("web");
        let site = site();
        let check = |found: Found| {
            assert_eq!(found.mail.as_deref(), Some("a@example.com"));
            let url = format!("{}x/executeQuery?q=usage", site.own);
            assert_eq!(found.url, Some(url));
            assert!(found.answer.unwrap().ends_with(b"1}}]"));
            let one = ("__Secure-1PSID".into(), "one".into());
            assert!(found.cookies.contains(&one), "{:?}", found.cookies);
        };
        // The person's window is never shown here: only FinalTools' panel does that.
        let places = RefCell::new(Vec::new());
        let stop = AtomicBool::new(false);
        fn show(page: &dyn Fn(Option<Page>)) -> Show<'_> {
            Show { dark: true, page }
        }
        let shows = |page: Option<Page>| places.borrow_mut().push(page.is_some());
        check(sign_in(&site, &web, &stop, show(&shows)).unwrap());
        assert_eq!(*places.borrow(), [true, false]);
        // Once more without the page that signs in.
        let again = Site {
            begins: format!("{}usage", site.own),
            own: site.own.clone(),
        };
        let began = Instant::now();
        check(look(&again, &web).unwrap());
        println!("looked in {:?}", began.elapsed());
        // It is given up.
        let nobody = Site {
            begins: format!("{}nobody", site.own),
            own: site.own.clone(),
        };
        let given_up = |page: Option<Page>| stop.store(page.is_some(), Ordering::Relaxed);
        let fresh = folder.0.join("fresh");
        let missed = sign_in(&nobody, &fresh, &stop, show(&given_up));
        assert_eq!(missed, Err(Missed::Stopped));
    }
}
