//! Music from the site's own page, in Edge's WebView2 that every Windows 11 has. It plays whatever the site plays to anybody,
//! with its ads, and takes the memory of a browser. The window it is in is never on the screen; but it has to be a shown one,
//! since the page loads nothing while it takes itself for hidden. The person signs in with the same browser, in a window
//! that is seen.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Mutex, TryLockError};
use std::time::{Duration, Instant};

use lang::{tr, trf, Lang};
use serde::Deserialize;
use serde_json::json;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    take_pwstr, wait_with_pump, AcceleratorKeyPressedEventHandler,
    AddScriptToExecuteOnDocumentCreatedCompletedHandler,
    CallDevToolsProtocolMethodCompletedHandler, ContentLoadingEventHandler,
    CoreWebView2EnvironmentOptions, CreateCoreWebView2CompositionControllerCompletedHandler,
    CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
    ExecuteScriptCompletedHandler, GetCookiesCompletedHandler, NavigationCompletedEventHandler,
    NewWindowRequestedEventHandler, ProcessFailedEventHandler, SourceChangedEventHandler,
    WebMessageReceivedEventHandler,
};
use windows062::core::{w, Interface, Result, HSTRING, PCWSTR, PWSTR};
use windows062::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows062::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows062::Win32::System::LibraryLoader::GetModuleHandleW;
use windows062::Win32::System::Threading::GetCurrentThreadId;
use windows062::Win32::UI::HiDpi::GetDpiForSystem;
use windows062::Win32::UI::WindowsAndMessaging::*;

use super::api::{is_song, Account, Unrenewed};
use super::deck::Track;
use super::{Ad, Heard, Sound, Voice, Why};
use crate::link::Input;
use crate::lock;
use crate::stage::{self, Frame, Nest};

const ESCAPE: u32 = 0x1b;
const SITE: &str = "https://music.youtube.com/";
/// Google's own page, which leads back to the site.
const SIGN_IN: &str =
    "https://accounts.google.com/ServiceLogin?service=youtube&ltmpl=music&passive=true\
    &continue=https%3A%2F%2Fwww.youtube.com%2Fsignin%3Faction_handle_signin%3Dtrue%26app%3Ddesktop\
    %26next%3Dhttps%253A%252F%252Fmusic.youtube.com%252F";
/// The same in English. Else it is in the language of Windows.
fn sign_in_page() -> Cow<'static, str> {
    match lang::current() {
        Lang::Zh => SIGN_IN.into(),
        Lang::En => format!("{SIGN_IN}&hl=en").into(),
    }
}
/// A page that did not go to the song by then is loaded anew.
const GOES: Duration = Duration::from_secs(12);
/// To forget who signed in.
const FORGETS: Duration = Duration::from_secs(15);
/// To ask Google who is signed in. Who waits for the person's lists waits for this as well, and not for ever.
const RENEWS: Duration = Duration::from_secs(10);
/// While the page plays, the site gives it other cookies for the same person. What it has is handed on this often.
const HANDS: Duration = Duration::from_secs(60);
/// A page that is at another song after this is told once more, before it is loaded anew.
const TWICE: Duration = Duration::from_secs(3);
/// It has gone to the place in the song by then, or goes on from where it is.
const SEEKS: Duration = Duration::from_secs(5);

/// So many times the page tells that it plays, twice a second, while it is not as loud as it is to be. After that it will not be.
const DEAF: u32 = 20;
/// Tells how the page's player is, twice a second and when something happens. It runs in each page before the page itself.
const TELLS: &str = r#"(() => {
  if (window.top !== window || location.origin !== 'https://music.youtube.com') return;
  const say = (what) => window.chrome.webview.postMessage(JSON.stringify(what));
  const skip = () => [...document.querySelectorAll('.ytp-skip-ad-button, .ytp-ad-skip-button-modern, .ytp-ad-skip-button')]
    .find((b) => b.offsetParent !== null);
  // Which of the songs it was told to play this is. A page that was gone to has it in its address.
  window.finaltoolsRun = new URLSearchParams(location.search).get('finaltools') || '';
  // A film fills the page, which is then the picture that is seen in place of the cover.
  const look = new CSSStyleSheet();
  look.replaceSync(`
    .finaltools-film .finaltools-above { transform: none !important; contain: none !important; filter: none !important;
      perspective: none !important; will-change: auto !important; clip-path: none !important; opacity: 1 !important;
      visibility: visible !important; overflow: visible !important; z-index: 2147483647 !important; }
    .finaltools-film #movie_player { position: fixed !important; inset: 0 !important; width: 100vw !important;
      height: 100vh !important; z-index: 2147483647 !important; background: #000 !important; border-radius: 0 !important; }
    .finaltools-film #movie_player video { left: 0 !important; top: 0 !important; width: 100vw !important;
      height: 100vh !important; object-fit: contain !important; }
    .finaltools-film #movie_player :is(.ytp-chrome-top, .ytp-chrome-bottom, .ytp-gradient-top, .ytp-gradient-bottom,
      .ytp-pause-overlay, .ytp-ce-element, .ytp-cards-teaser, .ytp-cards-button, .iv-branding, .ytp-bezel,
      .ytp-large-play-button, .ytp-cued-thumbnail-overlay) { display: none !important; }
    .finaltools-skips * { pointer-events: none !important; }
    .finaltools-skips .finaltools-skip, .finaltools-skips .finaltools-skip * { pointer-events: auto !important; }`);
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, look];
  window.finaltoolsFilm = new URLSearchParams(location.search).has('finaltools-film');
  // So does an ad, whatever it is before: its button is then on the page and not beyond its edge.
  const fill = (p) => {
    const fills = window.finaltoolsFilm || p.classList.contains('ad-showing');
    document.documentElement.classList.toggle('finaltools-film', fills);
    if (fills) {
      for (let e = p.parentElement; e && e !== document.body; e = e.parentElement) e.classList.add('finaltools-above');
    }
  };
  let known = null;
  const place = () => {
    const b = skip()?.getBoundingClientRect();
    return b && b.width > 0 ? [b.x + b.width / 2, b.y + b.height / 2] : null;
  };
  const words = (of) => [...document.querySelectorAll(of)].filter((e) => e.offsetParent !== null).map((e) => e.textContent);
  // In how many seconds it can be skipped: the one number in what the site says of that, in any language. One that cannot be
  // skipped at all has no such words.
  const waits = () => {
    const numbers = words('.ytp-ad-preview-text-modern')[0]?.match(/\d+/g) || [];
    return numbers.length === 1 && Number(numbers[0]) < 100 ? Number(numbers[0]) : null;
  };
  // Which one of how many it is, where there are more.
  const nth = () => {
    const of = words('.ytp-ad-simple-ad-badge')[0]?.match(/(\d{1,2})\s*\/\s*(\d{1,2})/);
    return of ? [Number(of[1]), Number(of[2])] : null;
  };
  // Where the button is right now. Whatever the site may have laid over it lets the click that comes next through.
  window.finaltoolsSkip = () => {
    const [at, b, all] = [place(), skip(), document.documentElement.classList];
    if (!at || !document.querySelector('#movie_player.ad-showing')) return null;
    b.classList.add('finaltools-skip');
    all.add('finaltools-skips');
    setTimeout(() => { b.classList.remove('finaltools-skip'); all.remove('finaltools-skips'); }, 400);
    return at;
  };
  const tell = () => {
    const p = document.querySelector('#movie_player');
    if (!p || !p.getPlayerState || !p.getVideoData) return;
    if (known !== p) {
      known = p;
      p.addEventListener('onError', tell);
    }
    fill(p);
    const song = p.getVideoData();
    const film = p.querySelector('video');
    say({
      run: window.finaltoolsRun, id: String(song.video_id || ''), wrong: String(song.errorCode || ''), at: p.getCurrentTime() || 0, of: p.getDuration() || 0,
      state: p.getPlayerState(), ad: p.classList.contains('ad-showing'), skips: !!place(), waits: waits(), nth: nth(),
      film: film?.currentTime || 0, film_of: Number.isFinite(film?.duration) ? film.duration : 0,
      volume: p.getVolume(), muted: !!p.isMuted(),
    });
  };
  setInterval(tell, 500);
  for (const name of ['playing', 'pause', 'seeked', 'ended']) document.addEventListener(name, tell, true);
})();"#;

enum Say {
    /// With its film or without.
    Start(u64, String, bool, f64),
    Pause(bool),
    Seek(f64),
    Volume(f64, bool),
    Skip,
    Page(Report),
    /// The browser is gone.
    Broke,
    End,
}

/// What [`TELLS`] says.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Report {
    /// The number it was given with the song. A text, since JavaScript has no numbers as large.
    run: String,
    id: String,
    at: f64,
    of: f64,
    /// −1 before it begins, 0 at the end, 1 while it plays, 2 while it rests, 3 while it waits, 5 when it could begin.
    state: i32,
    ad: bool,
    /// The page has a button to skip the ad by now.
    skips: bool,
    /// In so many seconds, as the page says.
    waits: Option<u32>,
    nth: Option<(u32, u32)>,
    /// Where the film is that is seen, which may be the ad, and how long that is.
    film: f64,
    film_of: f64,
    volume: f64,
    muted: bool,
    /// The site's word for what is wrong with this very song. It is the player's own, and is gone with the song: what an event
    /// tells may be of the one before.
    wrong: String,
}

pub struct Web {
    say: Sender<Say>,
    thread: u32,
}

impl Web {
    /// The browser keeps its files in this folder.
    pub fn new(folder: PathBuf, back: Sender<Input>) -> Web {
        let ((say, said), (tell, told)) = (channel(), channel());
        let own = say.clone();
        std::thread::spawn(move || {
            let mut message = MSG::default();
            // SAFETY: `message` outlives the call. From here on the thread has a queue, so that a message sent to it
            // arrives.
            let thread = unsafe {
                let _ = PeekMessageW(&mut message, None, WM_USER, WM_USER, PM_NOREMOVE);
                GetCurrentThreadId()
            };
            let _ = tell.send(thread);
            with_com(|| Work::new(folder, back, own).work(&said));
        });
        let thread = told.recv().unwrap_or_default();
        Web { say, thread }
    }

    fn say(&self, say: Say) {
        let _ = self.say.send(say);
        // SAFETY: no pointers. The thread goes on until this one says that it is over, so the number is still its own.
        let _ = unsafe { PostThreadMessageW(self.thread, WM_APP, WPARAM(0), LPARAM(0)) };
    }
}

impl Voice for Web {
    fn start(&mut self, run: u64, track: &Track, from: f64) {
        self.say(Say::Start(run, track.id.clone(), track.film, from));
    }

    fn ahead(&mut self, _: Option<&Track>) {}

    fn pause(&mut self, on: bool) {
        self.say(Say::Pause(on));
    }

    fn seek(&mut self, to: f64) {
        self.say(Say::Seek(to));
    }

    fn volume(&mut self, part: f64, muted: bool) {
        self.say(Say::Volume(part, muted));
    }

    fn skip(&mut self) {
        self.say(Say::Skip);
    }
}

impl Drop for Web {
    fn drop(&mut self) {
        self.say(Say::End);
    }
}

fn with_com(work: impl FnOnce()) {
    // SAFETY: no pointers; undone below on the same thread, once all that was made with it is gone.
    let here = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    work();
    if here {
        // SAFETY: as above.
        unsafe { CoUninitialize() };
    }
}

/// What is to be heard, against what the page tells.
struct Want {
    run: u64,
    id: String,
    /// Its film is to be seen.
    shows: bool,
    from: f64,
    plays: bool,
    volume: (f64, bool),
    /// When the page was told to go there, and that it is loaded anew already.
    asked: Instant,
    anew: bool,
    /// It was seen to be at the song.
    begun: bool,
    /// When it was told to go to the place it is to begin at, and to the song once more.
    sought: Option<Instant>,
    twice: bool,
    /// Where the ad was.
    film: Option<f64>,

    /// The song is over, or cannot be played. What the page does after it is its own idea.
    done: bool,
}

/// What to do with the page.
#[derive(Debug, PartialEq)]
enum Do {
    Tell(Sound),
    /// This, with the player as `p`.
    Script(String),
    /// To the song, on the page that is there.
    Go,
    Load,
}

impl Report {
    /// What there is to say of the ad.
    fn as_ad(&self) -> Ad {
        let left = (self.film_of - self.film).ceil();
        Ad {
            skips: self.skips,
            waits: self.waits.filter(|_| !self.skips),
            left: (self.film_of > 0.0 && left >= 0.0).then_some(left as u32),
            nth: self.nth,
        }
    }
}

impl Want {
    /// The page's volume, which may be from another time. It makes loud songs quieter by itself.
    fn loud(&self) -> String {
        let mute = if self.volume.1 { "mute" } else { "unMute" };
        format!("p.setVolume({}); p.{mute}();", self.of_a_hundred())
    }

    /// The page knows only whole numbers, and is silent at none, which only the person's own none is to be.
    fn of_a_hundred(&self) -> f64 {
        let volume = self.volume.0 * 100.0;
        if volume > 0.0 {
            volume.round().max(1.0)
        } else {
            0.0
        }
    }

    /// Whether the page tells of this song, and not of the one before. Without a number nobody knows.
    fn is_told_of(&self, now: &Report) -> bool {
        now.run.is_empty() || now.run == self.run.to_string()
    }

    /// Whether the page is as loud as it is to be.
    fn fits(&self, now: &Report) -> bool {
        let volume = self.of_a_hundred();
        let silent = (now.volume <= 0.0) == (volume <= 0.0);
        (now.volume - volume).abs() <= 1.0 && silent && now.muted == self.volume.1
    }

    fn hear(&mut self, now: &Report) -> Vec<Do> {
        let script = |s: &str| Do::Script(s.into());
        let mut todo = Vec::new();
        if !self.is_told_of(now) {
            return todo;
        }
        if !self.fits(now) {
            todo.push(Do::Script(self.loud()));
        }
        if self.done {
            if now.state == 1 {
                todo.push(script("p.pauseVideo();"));
            }
        } else if now.id == self.id && !now.wrong.is_empty() {
            self.done = true;
            todo.push(Do::Tell(Sound::Wrong(match now.wrong.as_str() {
                "auth" => Why::Gone,
                _ => Why::Unplayable,
            })));
        } else if now.ad {
            // One that hangs is not told, so that it is missed.
            let goes = self.film.replace(now.film) != Some(now.film);
            if goes || !self.plays {
                todo.push(Do::Tell(Sound::Ad(now.as_ad())));
            }
            match (now.state, self.plays) {
                (1, false) => todo.push(script("p.pauseVideo();")),
                (-1 | 2 | 5, true) => todo.push(script("p.playVideo();")),
                _ => {}
            }
        } else if now.id != self.id {
            if self.begun {
                // It went on to a song of its own.
                self.done = true;
                todo.extend([script("p.pauseVideo();"), Do::Tell(Sound::Over)]);
            } else if self.asked.elapsed() > GOES && !self.anew {
                self.anew = true;
                todo.push(Do::Load);
            } else {
                if now.state == 1 {
                    // It is the song before, unless the page has gone on since it said so.
                    let other = format!("p.getVideoData().video_id !== '{}'", self.id);
                    todo.push(Do::Script(format!("if ({other}) p.pauseVideo();")));
                }
                if self.asked.elapsed() > TWICE && !std::mem::replace(&mut self.twice, true) {
                    todo.push(Do::Go);
                }
            }
        } else {
            match now.state {
                0 if self.begun => {
                    self.done = true;
                    todo.push(Do::Tell(Sound::Over));
                }
                1 | 2 => {
                    if !self.begun && self.from > 1.0 && (now.at - self.from).abs() > 3.0 {
                        // Where it is until then is not where the person was.
                        if self.sought.is_none() {
                            todo.push(Do::Script(format!("p.seekTo({}, true);", self.from)));
                        }
                        let since = self.sought.get_or_insert_with(Instant::now);
                        if since.elapsed() < SEEKS {
                            if (now.state, self.plays) == (1, false) {
                                todo.push(script("p.pauseVideo();"));
                            }
                            return todo;
                        }
                    }
                    // Before that it was the page that wanted, or did not want, to begin.
                    let first = !std::mem::replace(&mut self.begun, true);
                    if first && self.shows {
                        todo.push(Do::Tell(Sound::Film(true)));
                    }
                    match (now.state, self.plays) {
                        (1, false) => todo.push(script("p.pauseVideo();")),
                        (2, true) if first => todo.push(script("p.playVideo();")),
                        _ => {
                            let of = Some(now.of).filter(|of| *of > 0.0);
                            let (at, plays) = (now.at, now.state == 1);
                            todo.push(Do::Tell(Sound::At { at, of, plays }));
                        }
                    }
                }
                -1 | 5 if self.plays => todo.push(script("p.playVideo();")),
                _ => {}
            }
        }
        todo
    }
}

struct Work {
    folder: PathBuf,
    back: Sender<Input>,
    say: Sender<Say>,
    browser: Option<Browser>,
    want: Option<Want>,
    volume: (f64, bool),
    /// The page has its player, which can be told what to do.
    ready: bool,
    /// Nothing of the page is heard, until it is as loud as it is to be.
    hushed: bool,
    /// How often it told since that it plays.
    deaf: u32,
    /// When the page's cookies were handed on.
    handed: Option<Instant>,
}

impl Work {
    fn new(folder: PathBuf, back: Sender<Input>, say: Sender<Say>) -> Work {
        Work {
            folder,
            back,
            say,
            browser: None,
            want: None,
            volume: (1.0, false),
            ready: false,
            hushed: false,
            deaf: 0,
            handed: None,
        }
    }

    fn work(mut self, said: &Receiver<Say>) {
        loop {
            // The browser hands its messages to a function here, which sends them the same way.
            while let Ok(say) = said.try_recv() {
                if !self.does(say) {
                    return;
                }
            }
            if !pump() {
                return;
            }
        }
    }

    fn tell(&self, sound: Sound) {
        if let Some(want) = &self.want {
            let _ = self.back.send(Input::Tube(Heard::Sound(want.run, sound)));
        }
    }

    /// False once it is over.
    fn does(&mut self, say: Say) -> bool {
        match say {
            Say::End => return false,
            Say::Start(run, id, shows, from) if is_song(&id) => {
                self.deaf = 0;
                self.want = Some(Want {
                    run,
                    shows,
                    from,
                    plays: true,
                    volume: self.volume,
                    asked: Instant::now(),
                    anew: false,
                    begun: false,
                    sought: None,
                    twice: false,
                    film: None,
                    done: false,
                    id,
                });
                if self.browser.is_some() {
                    self.go();
                    return true;
                }
                match self.open() {
                    Ok(browser) => {
                        self.browser = Some(browser);
                        self.load();
                    }
                    Err(_) => self.tell(Sound::Wrong(Why::NoWeb)),
                }
            }
            Say::Start(..) => {}
            Say::Pause(on) => {
                if let Some(want) = &mut self.want {
                    want.plays = !on;
                    self.script(if on {
                        "p.pauseVideo();"
                    } else {
                        "p.playVideo();"
                    });
                }
            }
            Say::Seek(to) => {
                if let Some(want) = &mut self.want {
                    want.from = to;
                    self.script(&format!("p.seekTo({to}, true);"));
                }
            }
            Say::Volume(part, muted) => {
                self.volume = (part, muted);
                if let Some(want) = &mut self.want {
                    want.volume = self.volume;
                    let loud = want.loud();
                    self.script(&loud);
                }
            }
            Say::Skip => {
                if let Some(browser) = &self.browser {
                    browser.skip();
                }
            }
            Say::Page(report) => {
                self.hand_on();
                let Some(want) = self.want.as_ref().filter(|w| w.is_told_of(&report)) else {
                    return true;
                };
                let fits = want.fits(&report);
                self.ready = true;
                if self.hushed {
                    self.hushed = !(fits && self.hush(false));
                    self.deaf += u32::from(report.ad || report.state == 1);
                    if self.hushed && self.deaf > DEAF {
                        // It would play for nobody. The next song begins with a new one.
                        self.browser = None;
                        self.tell(Sound::Wrong(Why::NoSound));
                        self.want = None;
                        return true;
                    }
                }
                let todo = self.want.as_mut().map(|w| w.hear(&report));
                for todo in todo.into_iter().flatten() {
                    match todo {
                        Do::Tell(sound) => self.tell(sound),
                        Do::Script(script) => self.script(&script),
                        Do::Go => self.go(),
                        Do::Load => self.load(),
                    }
                }
            }
            Say::Broke => {
                self.browser = None;
                self.tell(Sound::Wrong(Why::NoWeb));
            }
        }
        true
    }

    /// The page's cookies, if somebody is signed in there, for what is asked without it.
    fn hand_on(&mut self) {
        if self.handed.is_some_and(|at| at.elapsed() < HANDS) {
            return;
        }
        self.handed = Some(Instant::now());
        let back = self.back.clone();
        if let Some(browser) = &self.browser {
            // Without them all goes on as it was.
            let _ = browser.account(move |account| {
                let _ = back.send(Input::Tube(Heard::Cookies(account)));
            });
        }
    }

    /// To the song, on the page that is there if it has come so far: it need not be loaded once more.
    fn go(&mut self) {
        if !self.ready {
            return self.load();
        }
        if let Some(want) = &self.want {
            let (id, from, loud) = (&want.id, want.from, want.loud());
            // In one script, so that the page never tells of the song before with this one's number. If there is no player just
            // now, it is found out by what the page tells then.
            let named = format!(
                "window.finaltoolsRun = '{}'; window.finaltoolsFilm = {};",
                want.run, want.shows
            );
            let loads = with_player(&format!("p.loadVideoById('{id}', {from}); {loud}"));
            if let Some(browser) = &self.browser {
                browser.script(&format!("{named} {loads}"));
            }
        }
    }

    /// The whole browser, whatever the page's own volume is.
    fn hush(&self, on: bool) -> bool {
        let done = self.browser.as_ref().map(|b| b.hush(on));
        done.is_some_and(|d| d.is_ok())
    }

    fn load(&mut self) {
        self.ready = false;
        // The page begins as loud as it was the last time, or as it likes.
        (self.hushed, self.deaf) = (self.hush(true), 0);
        if let (Some(browser), Some(want)) = (&self.browser, &self.want) {
            let film = if want.shows { "&finaltools-film" } else { "" };
            let _ = browser.go(&format!(
                "{SITE}watch?v={}&finaltools={}{film}",
                want.id, want.run
            ));
        }
    }

    fn script(&self, what: &str) {
        if let Some(browser) = &self.browser {
            browser.script(&with_player(what));
        }
    }

    fn open(&self) -> Result<Browser> {
        let browser = Browser::open(&self.folder, unseen()?, true)?;
        browser.quiet()?;
        let (page, broke) = (self.say.clone(), self.say.clone());
        browser.listen(TELLS, move |report| {
            let _ = page.send(Say::Page(report));
        })?;
        let mut token = 0;
        let broken = ProcessFailedEventHandler::create(Box::new(move |_, about| {
            let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
            if let Some(about) = about {
                // SAFETY: called on the browser's own thread with a place that outlives the call.
                unsafe { about.ProcessFailedKind(&mut kind)? };
            }
            // The others are begun anew by themselves.
            if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED
                || kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
            {
                let _ = broke.send(Say::Broke);
            }
            Ok(())
        }));
        // SAFETY: as above.
        unsafe { browser.view.add_ProcessFailed(&broken, &mut token)? };
        Ok(browser)
    }
}

/// This, with the page's player as `p`, if it has one.
fn with_player(what: &str) -> String {
    let player = "document.querySelector('#movie_player')";
    format!("(p => {{ if (p && p.loadVideoById) {{ {what} }} }})({player});")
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
        // SAFETY: both are of this thread, and nothing uses them after this.
        unsafe {
            let _ = self.controller.Close();
            let _ = DestroyWindow(self.window);
        }
    }
}

/// Shown, and far from every screen. It has the size of a real one: in a small one the page puts one thing over the other, and
/// its button to skip an ad cannot be reached. And the shape of a film, which fills it.
fn unseen() -> Result<HWND> {
    let style = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
    // SAFETY: a class that Windows has; no pointers that outlive the call.
    unsafe {
        let scale = |n: i32| n * GetDpiForSystem() as i32 / 96;
        let window = CreateWindowExW(
            style,
            w!("STATIC"),
            w!(""),
            WS_POPUP,
            -32000,
            -32000,
            scale(1280),
            scale(720),
            None,
            None,
            None,
            None,
        )?;
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        Ok(window)
    }
}

impl Browser {
    /// In this window, which is this one's from here on.
    fn open(folder: &Path, window: HWND, films: bool) -> Result<Browser> {
        let made = Browser::within(folder, window, films);
        if made.is_err() {
            // SAFETY: it is of this thread, and nothing else knows it.
            let _ = unsafe { DestroyWindow(window) };
        }
        made
    }

    /// With `films` the page is drawn where a film is seen, if there is such a place, and not in the window.
    fn within(folder: &Path, window: HWND, films: bool) -> Result<Browser> {
        let wrong =
            |_| windows062::core::Error::from_hresult(windows062::Win32::Foundation::E_FAIL);
        // SAFETY: the calls are made on one thread, which hands out its messages meanwhile; what is given to them outlives
        // them or is counted by them.
        unsafe {
            // The same for all that use the folder at the same time: the site begins without a click, and does not rest
            // because nobody sees it. The media keys are not its own: this program has them for all it plays.
            let options = CoreWebView2EnvironmentOptions::default();
            options.set_additional_browser_arguments(
                "--autoplay-policy=no-user-gesture-required \
                 --disable-features=CalculateNativeWinOcclusion,HardwareMediaKeyHandling"
                    .into(),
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
            let environment = environment.ok_or_else(windows062::core::Error::empty)?;
            let place = films.then(stage::visual).flatten();
            let controller = match place {
                Some(place) => {
                    let environment = environment.cast::<ICoreWebView2Environment3>()?;
                    let (say, made) = channel();
                    let done = CreateCoreWebView2CompositionControllerCompletedHandler::create(
                        Box::new(move |wrong, made| {
                            let _ = say.send(wrong.map(|()| made));
                            Ok(())
                        }),
                    );
                    environment.CreateCoreWebView2CompositionController(window, &done)?;
                    let own = wait_with_pump(made).map_err(wrong)??;
                    let own = own.ok_or_else(windows062::core::Error::empty)?;
                    // The same interface by another edition's name.
                    let place = windows::core::Interface::as_raw(&place);
                    let place = windows062::core::IUnknown::from_raw_borrowed(&place);
                    own.SetRootVisualTarget(place)?;
                    own.cast()?
                }
                None => {
                    let (say, made) = channel();
                    let done = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
                        move |wrong, made| {
                            let _ = say.send(wrong.map(|()| made));
                            Ok(())
                        },
                    ));
                    environment.CreateCoreWebView2Controller(window, &done)?;
                    let own = wait_with_pump(made).map_err(wrong)??;
                    own.ok_or_else(windows062::core::Error::empty)?
                }
            };
            let (wide, high) = fit(window, &controller);
            if films {
                stage::drawn(wide as f32, high as f32);
            }
            let view = controller.CoreWebView2()?;
            Ok(Browser {
                window,
                controller,
                view,
            })
        }
    }

    fn hush(&self, on: bool) -> Result<()> {
        // SAFETY: called on the browser's thread.
        unsafe { self.view.cast::<ICoreWebView2_8>()?.SetIsMuted(on) }
    }

    fn go(&self, to: &str) -> Result<()> {
        // SAFETY: called on the browser's thread, and the text outlives the call.
        unsafe { self.view.Navigate(&HSTRING::from(to)) }
    }

    fn script(&self, script: &str) {
        let done = ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())));
        // SAFETY: as above.
        let _ = unsafe { self.view.ExecuteScript(&HSTRING::from(script), &done) };
    }

    /// The person's click on the page's own button to skip the ad, wherever it is by now.
    fn skip(&self) {
        let view = self.view.clone();
        let done = ExecuteScriptCompletedHandler::create(Box::new(move |_, place| {
            if let Ok(Some(at)) = serde_json::from_str(&place) {
                click(&view, at);
            }
            Ok(())
        }));
        let script = w!("window.finaltoolsSkip ? window.finaltoolsSkip() : null");
        // SAFETY: as above.
        let _ = unsafe { self.view.ExecuteScript(script, &done) };
    }

    /// Nobody sees it, so it is not to ask anybody or open anything.
    fn quiet(&self) -> Result<()> {
        let no = NewWindowRequestedEventHandler::create(Box::new(|_, about| {
            // SAFETY: called on the browser's thread.
            about.map_or(Ok(()), |about| unsafe { about.SetHandled(true) })
        }));
        let mut token = 0;
        // SAFETY: as above.
        unsafe {
            self.view
                .Settings()?
                .SetAreDefaultScriptDialogsEnabled(false)?;
            self.view.add_NewWindowRequested(&no, &mut token)
        }
    }

    /// Runs this in every page, and hands over what it says from the site.
    fn listen(&self, script: &str, on: impl Fn(Report) + 'static) -> Result<()> {
        let hears = WebMessageReceivedEventHandler::create(Box::new(move |_, about| {
            let Some(about) = about else { return Ok(()) };
            let (mut from, mut text) = (PWSTR::null(), PWSTR::null());
            // SAFETY: called on the browser's thread; each text is freed by whoever takes it.
            let (from, text) = unsafe {
                about.Source(&mut from)?;
                let from = take_pwstr(from);
                about.TryGetWebMessageAsString(&mut text)?;
                (from, take_pwstr(text))
            };
            if let (true, Ok(report)) = (from.starts_with(SITE), serde_json::from_str(&text)) {
                on(report);
            }
            Ok(())
        }));
        let added =
            AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(|_, _| Ok(())));
        let mut token = 0;
        // SAFETY: as above.
        unsafe {
            self.view.add_WebMessageReceived(&hears, &mut token)?;
            let script = HSTRING::from(script);
            self.view
                .AddScriptToExecuteOnDocumentCreated(&script, &added)
        }
    }

    fn cookies(&self) -> Result<ICoreWebView2CookieManager> {
        // SAFETY: as above.
        unsafe { self.view.cast::<ICoreWebView2_2>()?.CookieManager() }
    }

    /// Hands over the site's cookies, if they are somebody's.
    fn account(&self, on: impl FnOnce(Account) + 'static) -> Result<()> {
        account_of(&self.cookies()?, on)
    }

    /// Google's page leads to the site once somebody is signed in. Says who then, and ends what waits for messages. The site's
    /// cookies came with its answer: they are looked for as soon as its page begins, since all of that takes many seconds more,
    /// and once it is there if they were not.
    fn arrives(&self, say: Sender<Account>) -> Result<()> {
        let cookies = self.cookies()?;
        let look = move |view: Option<ICoreWebView2>| {
            let Some(view) = view else { return Ok(()) };
            if !place(&view)?.starts_with(SITE) {
                return Ok(());
            }
            let say = say.clone();
            account_of(&cookies, move |account| {
                let _ = say.send(account);
                // SAFETY: no pointers.
                unsafe { PostQuitMessage(0) };
            })
        };
        let again = look.clone();
        let begins = ContentLoadingEventHandler::create(Box::new(move |view, _| look(view)));
        let ends = NavigationCompletedEventHandler::create(Box::new(move |view, _| again(view)));
        let mut token = 0;
        // SAFETY: called on the browser's thread with a place that outlives the calls.
        unsafe {
            self.view.add_ContentLoading(&begins, &mut token)?;
            self.view.add_NavigationCompleted(&ends, &mut token)
        }
    }
}

fn account_of(
    cookies: &ICoreWebView2CookieManager,
    on: impl FnOnce(Account) + 'static,
) -> Result<()> {
    let read = GetCookiesCompletedHandler::create(Box::new(move |_, all| {
        let account = Account(all.map_or(Ok(vec![]), |all| pairs(&all))?);
        if account.is_somebody() {
            on(account);
        }
        Ok(())
    }));
    // SAFETY: called on the browser's thread, and the text outlives the call.
    unsafe { cookies.GetCookies(&HSTRING::from(SITE), &read) }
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

/// The person's click on what is there. The page's own buttons do nothing for one that a script makes.
fn click(view: &ICoreWebView2, (x, y): (f64, f64)) {
    for kind in ["mousePressed", "mouseReleased"] {
        let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|_, _| Ok(())));
        let about = json!({"type": kind, "x": x, "y": y, "button": "left", "clickCount": 1});
        let (what, about) = (
            w!("Input.dispatchMouseEvent"),
            HSTRING::from(about.to_string()),
        );
        // SAFETY: called on the browser's thread, and the texts outlive the call.
        let _ = unsafe { view.CallDevToolsProtocolMethod(what, &about, &done) };
    }
}

/// The browser fills its window, which is this large.
fn fit(window: HWND, controller: &ICoreWebView2Controller) -> (i32, i32) {
    let mut all = RECT::default();
    // SAFETY: both are of this thread, and `all` outlives the call.
    unsafe {
        let _ = GetClientRect(window, &mut all);
        let _ = controller.SetBounds(all);
    }
    (all.right, all.bottom)
}

thread_local! {
    /// The one in the window to sign in with, which is the only window of its thread.
    static SEEN: RefCell<Option<ICoreWebView2Controller>> = const { RefCell::new(None) };
}

extern "system" fn does(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_SIZE => {
            let own = SEEN.with(|s| s.try_borrow().ok().and_then(|s| s.clone()));
            if let Some(controller) = own {
                fit(window, &controller);
            }
            LRESULT(0)
        }
        // The window goes with the browser in it, once this is read. One in another goes with that.
        WM_CLOSE | WM_DESTROY => {
            // SAFETY: no pointers.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        // SAFETY: what Windows gave is given on as it is.
        _ => unsafe { DefWindowProcW(window, message, w, l) },
    }
}

/// What the window to sign in is called.
fn title() -> &'static str {
    tr!("登录 Google", "Sign In to Google")
}

/// In its place in a window, or else in the middle of the screen.
fn seen(nest: Option<Nest>) -> Result<HWND> {
    // SAFETY: the class lives as long as the process, and is registered once: the second time fails, and it is there. The
    // texts outlive the calls.
    unsafe {
        let module = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(does),
            hInstance: module,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: SIGNS,
            ..WNDCLASSW::default()
        };
        RegisterClassW(&class);
        if let Some(Nest { window, frame, .. }) = nest {
            return CreateWindowExW(
                WS_EX_NOPARENTNOTIFY,
                SIGNS,
                &HSTRING::from(title()),
                WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
                frame.left,
                frame.top,
                frame.wide,
                frame.high,
                Some(HWND(window as _)),
                None,
                Some(module),
                None,
            );
        }
        let scale = |n: i32| n * GetDpiForSystem() as i32 / 96;
        let screen = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let (width, height) = (scale(520).min(screen.0), scale(720).min(screen.1 * 9 / 10));
        let window = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            SIGNS,
            &HSTRING::from(title()),
            WS_OVERLAPPEDWINDOW,
            (screen.0 - width) / 2,
            (screen.1 - height) / 2,
            width,
            height,
            None,
            None,
            Some(module),
            None,
        )?;
        let _ = ShowWindow(window, SW_SHOW);
        let _ = SetForegroundWindow(window);
        Ok(window)
    }
}

/// The class of the window to sign in with, by which it is found in another.
const SIGNS: PCWSTR = w!("FinalToolsSignIn");

/// How often a page to sign in with was asked for in another window, and up to which of them they are not wanted any more. A
/// page takes a while to be there, and the person may be gone by then.
static PAGES: AtomicU64 = AtomicU64::new(0);
static LEFT: AtomicU64 = AtomicU64::new(0);

/// The number for the next one.
pub fn next_page() -> u64 {
    PAGES.fetch_add(1, Ordering::SeqCst) + 1
}

fn is_left(nest: Option<Nest>) -> bool {
    nest.is_some_and(|n| n.ask <= LEFT.load(Ordering::SeqCst))
}

/// The page to sign in with is to be there in this window from here on.
pub fn move_page(window: isize, frame: Frame) {
    let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
    if let Some(page) = page_in(window) {
        let (left, top, wide, high) = (frame.left, frame.top, frame.wide, frame.high);
        // SAFETY: no pointers. A window that is gone does nothing.
        let _ = unsafe { SetWindowPos(page, None, left, top, wide, high, flags) };
    }
}

/// The page to sign in that is in this window.
fn page_in(window: isize) -> Option<HWND> {
    // In no window would be among all there are, and that one is somebody else's.
    let window = (window != 0).then_some(HWND(window as _))?;
    // SAFETY: the name outlives the call. In a window that is gone there is none.
    unsafe { FindWindowExW(Some(window), None, SIGNS, None) }.ok()
}

/// The person does not want to sign in there any more, also when the page is not there yet.
pub fn close_page(window: isize) {
    LEFT.store(PAGES.load(Ordering::SeqCst), Ordering::SeqCst);
    if let Some(page) = page_in(window) {
        // SAFETY: no pointers. A window that is gone does nothing.
        unsafe {
            let _ = ShowWindowAsync(page, SW_HIDE);
            let _ = PostMessageW(Some(page), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

/// `accounts.google.com` of its address.
fn host(address: &str) -> &str {
    let rest = address.split_once("://").map_or("", |a| a.1);
    rest.split('/').next().unwrap_or_default()
}

/// Opens a window for the person to sign in, in another one or by itself, and tells who did, or that it was closed.
pub fn sign_in(folder: PathBuf, nest: Option<Nest>, back: Sender<Input>) {
    std::thread::spawn(move || {
        with_com(|| {
            let (say, came) = channel();
            let wrong = signs(&folder, nest, &say, &back);
            SEEN.with(|s| s.take());
            let account = came.try_iter().last();
            if wrong.is_err() && account.is_none() && !is_left(nest) {
                let _ = back.send(Input::Tube(Heard::NoWindow));
            }
            let _ = back.send(Input::Tube(Heard::Account(account)));
        });
    });
}

/// Until the person is signed in or the window is closed.
fn signs(
    folder: &Path,
    nest: Option<Nest>,
    say: &Sender<Account>,
    back: &Sender<Input>,
) -> Result<()> {
    if is_left(nest) {
        return Ok(());
    }
    let browser = Browser::open(folder, seen(nest)?, false)?;
    // What closes the window may have been read while the browser was made. From here on it ends what is below.
    if is_left(nest) {
        return Ok(());
    }
    SEEN.with(|s| s.replace(Some(browser.controller.clone())));
    fit(browser.window, &browser.controller);
    let window = browser.window;
    let escape = AcceleratorKeyPressedEventHandler::create(Box::new(|_, about| {
        let Some(about) = about else { return Ok(()) };
        let (mut kind, mut key) = (COREWEBVIEW2_KEY_EVENT_KIND::default(), 0);
        // SAFETY: called on the window's thread, and the places outlive the calls.
        unsafe {
            about.KeyEventKind(&mut kind)?;
            about.VirtualKey(&mut key)?;
            if kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN && key == ESCAPE {
                PostQuitMessage(0);
            }
        }
        Ok(())
    }));
    let back = back.clone();
    // Who is asked for a password should see by whom.
    let named = SourceChangedEventHandler::create(Box::new(move |view, _| {
        let Some(view) = view else { return Ok(()) };
        let place = place(&view)?;
        let title = trf!("登录 Google（{}）", "Sign In to Google ({})", host(&place));
        let _ = back.send(Input::Tube(Heard::Asks(host(&place).into())));
        // SAFETY: called on the window's thread, and the text outlives the call.
        unsafe { SetWindowTextW(window, &HSTRING::from(title)) }
    }));
    let mut token = 0;
    // SAFETY: as above.
    unsafe {
        browser
            .controller
            .add_AcceleratorKeyPressed(&escape, &mut token)?;
        if nest.is_some() {
            // The person pressed something for it, and types here from here on.
            let why = COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC;
            let _ = browser.controller.MoveFocus(why);
        }
        browser.view.add_SourceChanged(&named, &mut token)?;
    }
    browser.arrives(say.clone())?;
    browser.go(&sign_in_page())?;
    while pump() {}
    Ok(())
}

fn pairs(all: &ICoreWebView2CookieList) -> Result<Vec<(String, String)>> {
    let mut count = 0;
    // SAFETY: called on the browser's thread; the texts are freed by whoever takes them.
    unsafe {
        all.Count(&mut count)?;
        let pair = |n| {
            let (cookie, mut name, mut value) =
                (all.GetValueAtIndex(n)?, PWSTR::null(), PWSTR::null());
            cookie.Name(&mut name)?;
            let name = take_pwstr(name);
            cookie.Value(&mut value)?;
            Ok((name, take_pwstr(value)))
        };
        (0..count).map(pair).collect()
    }
}

/// Held while the browser is asked for who signed in, and while it is to forget them: a page on its way through Google's would
/// have it know the person again.
static ASKS: Mutex<()> = Mutex::new(());
/// Counts how often it was to forget. What was asked before ends then.
static FORGOT: AtomicU64 = AtomicU64::new(0);

/// What the browser knows of who signed in by now. Google's page leads from one site to the next without a word as long as it
/// knows the person itself, and the site has new cookies then. Nobody sees it, and it takes a while.
pub fn renew(folder: &Path) -> std::result::Result<Account, Unrenewed> {
    if matches!(folder.try_exists(), Ok(false)) {
        return Err(Unrenewed::Nobody);
    }
    let (done, is_done) = channel();
    let folder = folder.to_path_buf();
    let forgot = FORGOT.load(Ordering::SeqCst);
    std::thread::spawn(move || {
        let _own = lock(&ASKS);
        with_com(|| {
            let came = renews(&folder, forgot).unwrap_or(Err(Unrenewed::NoWeb));
            let _ = done.send(came);
        });
    });
    let came = is_done.recv_timeout(RENEWS);
    came.unwrap_or(Err(Unrenewed::Late))
}

fn renews(folder: &Path, forgot: u64) -> Result<std::result::Result<Account, Unrenewed>> {
    let by = Instant::now() + RENEWS;
    let goes_on = || Instant::now() < by && FORGOT.load(Ordering::SeqCst) == forgot;
    let browser = Browser::open(folder, unseen()?, false)?;
    browser.quiet()?;
    browser.hush(true)?;
    let (say, came) = channel();
    browser.arrives(say)?;
    let asks = Rc::new(Cell::new(false));
    let own = asks.clone();
    let asked = SourceChangedEventHandler::create(Box::new(move |view, _| {
        let Some(view) = view else { return Ok(()) };
        if asks_the_person(&place(&view)?) {
            own.set(true);
            // SAFETY: no pointers.
            unsafe { PostQuitMessage(0) };
        }
        Ok(())
    }));
    let mut token = 0;
    // SAFETY: called on the browser's thread with a place that outlives the call. The timer has no function and no window: it
    // is a message for this thread, which looks whether to go on then, and goes with it.
    unsafe {
        browser.view.add_SourceChanged(&asked, &mut token)?;
        SetTimer(None, 0, 200, None);
    }
    if goes_on() {
        browser.go(SIGN_IN)?;
        while pump() && goes_on() {}
    }
    let nobody = match asks.get() {
        true => Unrenewed::Nobody,
        false => Unrenewed::Late,
    };
    Ok(came.try_iter().last().ok_or(nobody))
}

/// Google's page wants a name, a password or a choice, and leads nowhere by itself.
fn asks_the_person(address: &str) -> bool {
    let page = address.split(['?', '#']).next().unwrap_or_default();
    host(address) == "accounts.google.com" && page.contains("/signin/")
}

/// The browser forgets who signed in. Waits until it did; false when it still may know.
pub fn forget(folder: &Path) -> bool {
    FORGOT.fetch_add(1, Ordering::SeqCst);
    let by = Instant::now() + RENEWS;
    // One that hangs has not begun to go anywhere, so it is not waited for for ever.
    let _own = loop {
        match ASKS.try_lock() {
            Ok(own) => break Some(own),
            Err(TryLockError::Poisoned(own)) => break Some(own.into_inner()),
            Err(TryLockError::WouldBlock) if Instant::now() > by => break None,
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    // What cannot be looked at may still be there.
    let is_gone = || matches!(folder.try_exists(), Ok(false));
    if is_gone() || clears(folder) {
        return true;
    }
    // It cannot be asked, as when WebView2 is gone. Then all it knows goes. The one that played may hold it for a moment yet.
    (0..10).any(|n| {
        std::thread::sleep(Duration::from_millis(100 * n));
        std::fs::remove_dir_all(folder).is_ok() || is_gone()
    })
}

fn clears(folder: &Path) -> bool {
    let (done, is_done) = channel();
    let folder = folder.to_path_buf();
    std::thread::spawn(move || {
        with_com(|| {
            let forgets = || {
                let browser = Browser::open(&folder, unseen()?, false)?;
                // SAFETY: called on the browser's thread.
                unsafe { browser.cookies()?.DeleteAllCookies()? };
                // Closed at once it might not have come to it yet: this is answered after that.
                let (say, answered) = channel();
                let read = GetCookiesCompletedHandler::create(Box::new(move |wrong, all| {
                    let left = wrong.and_then(|()| all.map_or(Ok(vec![]), |all| pairs(&all)));
                    let _ = say.send(left.is_ok_and(|left| !Account(left).is_somebody()));
                    Ok(())
                }));
                // SAFETY: as above.
                unsafe { browser.cookies()?.GetCookies(&HSTRING::from(SITE), &read)? };
                Result::Ok(wait_with_pump(answered).unwrap_or(false))
            };
            let _ = done.send(forgets().unwrap_or(false));
        });
    });
    is_done.recv_timeout(FORGETS).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn want() -> Want {
        Want {
            run: 1,
            id: "aaaaaaaaaaa".into(),
            shows: false,
            from: 0.0,
            plays: true,
            volume: (0.5, false),
            asked: Instant::now(),
            anew: false,
            begun: false,
            sought: None,
            twice: false,
            film: None,
            done: false,
        }
    }

    fn report(id: &str, state: i32, at: f64) -> Report {
        Report {
            id: id.repeat(11),
            at,
            of: 100.0,
            state,
            volume: 50.0,
            ..Report::default()
        }
    }

    fn at(at: f64, plays: bool) -> Do {
        let of = Some(100.0);
        Do::Tell(Sound::At { at, of, plays })
    }

    #[test]
    fn a_page_that_is_not_wanted_any_more_does_not_come() {
        let nest = || {
            Some(Nest {
                window: 0,
                frame: Frame::default(),
                ask: next_page(),
            })
        };
        let first = nest();
        assert!(!is_left(first) && !is_left(None));
        close_page(0);
        assert!(is_left(first) && !is_left(nest()));
    }

    #[test]
    fn a_song_begins_goes_on_and_ends() {
        let mut want = want();
        assert_eq!(want.hear(&report("", -1, 0.0)), []);
        let play = Do::Script("p.playVideo();".into());
        assert_eq!(want.hear(&report("a", -1, 0.0)), [play]);
        assert_eq!(want.hear(&report("a", 3, 0.0)), []);
        assert_eq!(want.hear(&report("a", 1, 2.0)), [at(2.0, true)]);
        // The page rests by itself, as when it asks whether somebody is there.
        assert_eq!(want.hear(&report("a", 2, 3.0)), [at(3.0, false)]);
        assert_eq!(want.hear(&report("a", 0, 100.0)), [Do::Tell(Sound::Over)]);
        // What it plays next is not wanted.
        let rest = Do::Script("p.pauseVideo();".into());
        assert_eq!(want.hear(&report("b", 1, 0.0)), [rest]);
        assert_eq!(want.hear(&report("b", 2, 0.0)), []);
    }

    #[test]
    fn a_page_that_went_on_by_itself_is_at_the_end() {
        let mut want = want();
        want.hear(&report("a", 1, 2.0));
        let rest = Do::Script("p.pauseVideo();".into());
        let all = [rest, Do::Tell(Sound::Over)];
        assert_eq!(want.hear(&report("b", 1, 0.0)), all);
    }

    #[test]
    fn it_goes_on_from_where_it_was_as_loud_as_it_was() {
        let mut want = want();
        (want.from, want.volume) = (40.0, (0.2, true));
        let seek = Do::Script("p.seekTo(40, true);".into());
        let loud = Do::Script("p.setVolume(20); p.mute();".into());
        assert_eq!(want.hear(&report("a", 1, 0.0)), [loud, seek]);
        // Until it is there it does not say so, and is not sent there again.
        let quiet = |at| Report {
            volume: 20.0,
            muted: true,
            ..report("a", 1, at)
        };
        assert_eq!(want.hear(&quiet(0.5)), []);
        // Nor does it go on when the person wants it to rest.
        want.plays = false;
        let rest = Do::Script("p.pauseVideo();".into());
        assert_eq!(want.hear(&quiet(0.5)), [rest]);
        want.plays = true;
        assert_eq!(want.hear(&quiet(40.2)), [at(40.2, true)]);
        assert_eq!(
            want.hear(&quiet(3.0)),
            [at(3.0, true)],
            "the person went back"
        );
        // One that cannot be gone to is played from where it is.
        let mut want = self::want();
        want.from = 40.0;
        want.hear(&report("a", 1, 0.0));
        let Some(long_ago) = Instant::now().checked_sub(SEEKS * 2) else {
            return;
        };
        want.sought = Some(long_ago);
        assert_eq!(want.hear(&report("a", 1, 6.0)), [at(6.0, true)]);
    }

    #[test]
    fn the_song_before_is_not_heard_and_not_taken_for_this_one() {
        let mut want = want();
        let run = |run: &str| Report {
            run: run.into(),
            ..report("a", 1, 9.0)
        };
        assert!(want.is_told_of(&run("1")) && want.is_told_of(&run("")));
        assert!(!want.is_told_of(&run("7")));
        let rest =
            Do::Script("if (p.getVideoData().video_id !== 'aaaaaaaaaaa') p.pauseVideo();".into());
        assert_eq!(want.hear(&report("b", 1, 9.0)), [rest]);
        let Some(before) = Instant::now().checked_sub(TWICE * 2) else {
            return;
        };
        want.asked = before;
        assert_eq!(want.hear(&report("b", 2, 9.0)), [Do::Go]);
        assert_eq!(want.hear(&report("b", 2, 9.0)), []);
        assert_eq!(want.hear(&report("a", 1, 0.0)), [at(0.0, true)]);
    }

    #[test]
    fn a_page_is_heard_once_it_is_as_loud_as_it_is_to_be() {
        let mut want = want();
        assert!(want.fits(&report("", -1, 0.0)));
        want.volume.1 = true;
        assert!(!want.fits(&report("", -1, 0.0)));
        want.volume = (0.2, false);
        assert!(!want.fits(&report("", -1, 0.0)));
    }

    #[test]
    fn how_long_an_ad_goes_on_is_told_as_the_page_says_it() {
        let read = |text: &str| serde_json::from_str::<Report>(text).unwrap().as_ad();
        let first =
            r#"{"ad":true,"skips":false,"waits":4,"nth":[1,2],"film":1.6,"film_of":20.041}"#;
        let (left, nth) = (Some(19), Some((1, 2)));
        let ad = Ad {
            waits: Some(4),
            left,
            nth,
            skips: false,
        };
        assert_eq!(read(first), ad);
        // The words are there for a moment beside the button.
        let skips = Ad {
            skips: true,
            waits: None,
            ..ad
        };
        assert_eq!(read(&first.replace("false", "true")), skips);
        // One that cannot be skipped, and one that has not come yet.
        let alone = r#"{"ad":true,"waits":null,"nth":null,"film":0.05,"film_of":15.041}"#;
        assert_eq!((read(alone).waits, read(alone).left), (None, Some(15)));
        assert_eq!(read(r#"{"ad":true,"film":0,"film_of":0}"#), Ad::default());
    }

    #[test]
    fn an_ad_is_told_and_a_page_that_hangs_is_loaded_once_more() {
        let mut want = want();
        let ad = Report {
            ad: true,
            ..report("c", 1, 1.0)
        };
        assert_eq!(want.hear(&ad), [Do::Tell(Sound::Ad(Ad::default()))]);
        // One that hangs is not told.
        assert_eq!(want.hear(&ad), []);
        let goes = Report { film: 1.5, ..ad };
        assert_eq!(want.hear(&goes), [Do::Tell(Sound::Ad(Ad::default()))]);
        let Some(long_ago) = Instant::now().checked_sub(GOES * 2) else {
            return;
        };
        (want.asked, want.twice) = (long_ago, true);
        assert_eq!(want.hear(&report("b", 2, 0.0)), [Do::Load]);
        assert_eq!(want.hear(&report("b", 2, 0.0)), []);
    }

    #[test]
    fn an_error_is_told_of_the_song_that_has_it_only() {
        let wrong = |run: &str, id: &str, word: &str| Report {
            run: run.into(),
            wrong: word.into(),
            ..report(id, 0, 5.0)
        };
        let mut want = want();
        // Of the song before, and of this very song when it was played before.
        assert_eq!(want.hear(&wrong("1", "b", "auth")), []);
        assert_eq!(want.hear(&wrong("7", "a", "auth")), []);
        assert!(!want.done);
        // While it plays as well: then it is not over.
        want.hear(&report("a", 1, 5.0));
        let gone = [Do::Tell(Sound::Wrong(Why::Gone))];
        assert_eq!(want.hear(&wrong("1", "a", "auth")), gone);
        assert_eq!(want.hear(&wrong("1", "a", "auth")), []);
        // What the page plays instead is not wanted.
        let rest = Do::Script("p.pauseVideo();".into());
        assert_eq!(want.hear(&report("b", 1, 0.0)), [rest]);
        let other = [Do::Tell(Sound::Wrong(Why::Unplayable))];
        assert_eq!(self::want().hear(&wrong("", "a", "fmt.x")), other);
    }

    #[test]
    fn google_asks_the_person_on_its_own_pages_only() {
        let page = "https://accounts.google.com/v3/signin/identifier?service=youtube";
        assert!(asks_the_person(page));
        assert!(!asks_the_person(SIGN_IN));
        assert_eq!(sign_in_page(), SIGN_IN);
        lang::with(Lang::En, || {
            assert!(sign_in_page().ends_with("%252F&hl=en"));
            assert!(!asks_the_person(&sign_in_page()));
        });
        assert!(!asks_the_person(
            "https://www.youtube.com/signin/?action_handle_signin=true"
        ));
    }

    #[test]
    #[ignore = "opens Google's page, over the network, in a browser that knows nobody"]
    fn a_browser_that_knows_nobody_says_so_soon() {
        let folder = crate::tests::Folder::new();
        let web = folder.0.join("web");
        assert!(renew(&web) == Err(Unrenewed::Nobody));
        std::fs::create_dir(&web).unwrap();
        let began = Instant::now();
        let came = renew(&web);
        println!("{:?} after {:?}", came.as_ref().err(), began.elapsed());
        assert!(came == Err(Unrenewed::Nobody));
        // One that is to forget who signed in does not wait until the other is through, nor does that one say anybody.
        let own = web.clone();
        let asked = std::thread::spawn(move || self::renew(&own));
        std::thread::sleep(Duration::from_millis(300));
        assert!(forget(&web));
        assert!(asked.join().unwrap().is_err());
        assert!(ASKS.try_lock().is_ok());
        // The browser lets go of its files a moment later.
        std::thread::sleep(Duration::from_secs(2));
    }

    #[test]
    #[ignore = "opens the site, over the network, in a browser that has the cookie of nobody"]
    fn who_signed_in_is_known_before_all_of_the_site_is_there() {
        let folder = crate::tests::Folder::new();
        with_com(|| {
            let browser = Browser::open(&folder.0.join("web"), unseen().unwrap(), false).unwrap();
            // SAFETY: called on the browser's thread, and the texts are constants.
            unsafe {
                let cookies = browser.cookies().unwrap();
                let (name, value) = (w!("SAPISID"), w!("nobody"));
                let one = cookies.CreateCookie(name, value, w!(".youtube.com"), w!("/"));
                let one = one.unwrap();
                one.SetIsSecure(true).unwrap();
                cookies.AddOrUpdateCookie(&one).unwrap();
            }
            let began = Instant::now();
            let whole = Rc::new(Cell::new(None));
            let own = whole.clone();
            let ends = NavigationCompletedEventHandler::create(Box::new(move |_, _| {
                own.set(Some(began.elapsed()));
                Ok(())
            }));
            let mut token = 0;
            // SAFETY: as above.
            unsafe { browser.view.add_NavigationCompleted(&ends, &mut token) }.unwrap();
            let (say, came) = channel();
            browser.arrives(say).unwrap();
            browser.go(SITE).unwrap();
            while pump() {}
            let known = began.elapsed();
            assert!(came.try_iter().last().is_some_and(|a| a.is_somebody()));
            assert_eq!(whole.get(), None, "it waited for all of the page");
            let by = Instant::now() + Duration::from_secs(40);
            // SAFETY: no pointers. A message for this thread, so that it looks at the time.
            unsafe { SetTimer(None, 0, 200, None) };
            while whole.get().is_none() && Instant::now() < by && pump() {}
            println!("known after {known:?}, all there after {:?}", whole.get());
        });
    }

    #[test]
    #[ignore = "opens Google's page, over the network, in a window that nobody sees"]
    fn a_page_that_is_closed_makes_room_for_the_next() {
        let folder = crate::tests::Folder::new();
        let within = unseen().unwrap();
        let window = within.0 as isize;
        let (back, heard) = channel();
        let frame = Frame {
            wide: 900,
            high: 600,
            ..Frame::default()
        };
        // Closed while the browser is being made, and once its page is there.
        for asks in [false, true] {
            let ask = next_page();
            let nest = Some(Nest { window, frame, ask });
            sign_in(folder.0.join("web"), nest, back.clone());
            // SAFETY: no pointers. A message for this thread, so that it looks at the time.
            unsafe { SetTimer(None, 0, 20, None) };
            let by = Instant::now() + Duration::from_secs(20);
            let is_there = |heard: &Receiver<Input>| match asks {
                false => page_in(window).is_some(),
                true => {
                    matches!(heard.try_recv(), Ok(Input::Tube(Heard::Asks(host))) if host == "accounts.google.com")
                }
            };
            while !is_there(&heard) {
                assert!(Instant::now() < by && pump());
            }
            let began = Instant::now();
            close_page(window);
            let end = loop {
                assert!(Instant::now() < by && pump());
                match heard.try_recv() {
                    Ok(Input::Tube(Heard::Asks(_))) | Err(_) => {}
                    Ok(end) => break end,
                }
            };
            println!("closed after {:?}", began.elapsed());
            assert!(matches!(end, Input::Tube(Heard::Account(None))));
            assert!(page_in(window).is_none());
        }
        // SAFETY: made above, on this thread.
        unsafe { DestroyWindow(within) }.unwrap();
    }

    #[test]
    fn the_window_is_named_after_who_asks() {
        assert_eq!(
            host("https://accounts.google.com/x?y=https://z/"),
            "accounts.google.com"
        );
        assert_eq!(host("about:blank"), "");
    }
}
