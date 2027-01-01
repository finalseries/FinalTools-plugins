//! What FinalTools speaks with: it hands on what it hears to the window in the panel ([`crate::app`]), or, for a FinalTools
//! that has no place for one, to a panel of components and the thread that draws it when the house changed.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use ft_plugin_guest::core::protocol::{RecordOutcome, ToPlugin};
use ft_plugin_guest::core::settings::{Page, Value};
use ft_plugin_guest::{Host, Plugin};
use lang::tr;

use crate::app::{self, Ask};
use crate::kept::{Account, Folder};
use crate::link::{Link, Patience};
use crate::panel::{Desktop, Panel};
use crate::sign_in::Ways;
use crate::window::{Begin, Bell, Line, Tools};
use crate::{login, page, win};

/// How long `Open` waits for the house, so that the first tree is mostly the real one.
const FIRST: Duration = Duration::from_millis(150);
/// How long the end waits for what the person pressed last; FinalTools gives two seconds.
const LAST: Duration = Duration::from_millis(500);
/// A house says many things at once, which are drawn together.
const TOGETHER: Duration = Duration::from_millis(30);

fn ways() -> Ways {
    Ways {
        find: Arc::new(login::find),
        browse: Arc::new(win::browse),
    }
}

struct Windows {
    wake: Sender<()>,
}

impl Desktop for Windows {
    fn ways(&self) -> Ways {
        ways()
    }

    fn wake(&self) -> Sender<()> {
        self.wake.clone()
    }

    fn let_go(&self) -> Arc<AtomicBool> {
        win::let_go()
    }

    fn link(&self, account: Account) -> Link {
        let wake = self.wake.clone();
        Link::new(account, Patience::default(), move || {
            let _ = wake.send(());
        })
    }
}

#[derive(Default)]
pub struct HomeAssistant {
    /// Only for a FinalTools without a place for the window.
    open: Option<Arc<Mutex<Panel>>>,
    /// Home Assistant could not be told that the person signed out in the settings.
    untold: Arc<AtomicBool>,
    /// Ends when it was told, or not.
    telling: Option<Receiver<()>>,
}

fn held(panel: &Mutex<Panel>) -> MutexGuard<'_, Panel> {
    panel.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Draws until the panel is gone.
fn draw(panel: &Weak<Mutex<Panel>>, woken: &Receiver<()>) {
    while woken.recv().is_ok() {
        std::thread::sleep(TOGETHER);
        while woken.try_recv().is_ok() {}
        let Some(panel) = panel.upgrade() else { return };
        held(&panel).renewed();
    }
}

/// All the window needs. The connection is on its way before there is one.
fn show(host: &Host) -> Ask {
    let folder = Folder::new(host.data_dir());
    let line = folder
        .account()
        .map(|account| Line::new(account, Patience::default(), Bell::default()));
    Ask::Show(Box::new(Begin {
        folder,
        line,
        remote: host.remote(),
        tools: Tools {
            ways: ways(),
            let_go: Arc::new(win::let_go),
            patience: Patience::default(),
        },
    }))
}

impl HomeAssistant {
    fn open(&mut self, host: &Host) {
        self.close();
        let (wake, woken) = channel();
        let folder = Folder::new(host.data_dir());
        let mut panel = Panel::new(host.remote(), Box::new(Windows { wake }), folder);
        if let Some(link) = &panel.link {
            let end = Instant::now() + FIRST;
            while !link.view().known {
                let left = end.saturating_duration_since(Instant::now());
                if woken.recv_timeout(left) == Err(RecvTimeoutError::Timeout) {
                    break;
                }
            }
        }
        panel.draw();
        let panel = Arc::new(Mutex::new(panel));
        let own = Arc::downgrade(&panel);
        std::thread::spawn(move || draw(&own, &woken));
        self.open = Some(panel);
    }

    fn close(&mut self) {
        let Some(panel) = self.open.take() else {
            return;
        };
        let link = held(&panel).close();
        // What was pressed last is to be there before the connection goes.
        if let Some(link) = link {
            let end = Instant::now() + LAST;
            while !link.view().busy.is_empty() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    /// The account is gone from this computer when this returns, and Home Assistant is told.
    fn sign_out(&mut self, host: &Host) -> Result<(), String> {
        let folder = Folder::new(host.data_dir());
        let account = folder.account();
        if !folder.forget_account() {
            return Err(tr!(
                "没能删掉登录信息，请再试一次",
                "Couldn’t delete your sign-in. Try again"
            )
            .into());
        }
        // A FinalTools with a page for the settings has a place for the window as well.
        if host.is_hosted() {
            app::ask(Ask::SignedOut);
        }
        let Some(account) = account else {
            return Ok(());
        };
        // It is about this account from here on.
        self.untold.store(false, Ordering::Relaxed);
        let (untold, remote) = (self.untold.clone(), host.remote());
        let (done, telling) = channel();
        std::thread::spawn(move || {
            if login::sign_out(&account).is_err() {
                untold.store(true, Ordering::Relaxed);
                remote.settings(page::page(&folder, true));
            }
            let _ = done.send(());
        });
        self.telling = Some(telling);
        Ok(())
    }
}

impl Plugin for HomeAssistant {
    fn started(&mut self, host: &mut Host) {
        lang::told(&host.language());
        if host.is_hosted() {
            app::begin();
        }
    }

    fn handle(&mut self, message: ToPlugin, _: &[u8], host: &mut Host) {
        if host.is_hosted() {
            return app::ask(match message {
                ToPlugin::Open { .. } => show(host),
                ToPlugin::Close => Ask::Leave,
                ToPlugin::Input { text } => Ask::Typed(text),
                ToPlugin::Event { event } => Ask::Event(event),
                _ => return,
            });
        }
        match (message, &self.open) {
            (ToPlugin::Open { .. }, _) => self.open(host),
            (ToPlugin::Close, _) => self.close(),
            (ToPlugin::Input { text }, Some(panel)) => held(panel).typed(&text),
            (ToPlugin::Event { event }, Some(panel)) => held(panel).event(event),
            _ => {}
        }
    }

    fn theme(&mut self, dark: bool, host: &mut Host) {
        if host.is_hosted() {
            app::ask(Ask::Theme(dark));
        }
    }

    fn language(&mut self, language: &str, host: &mut Host) {
        lang::told(language);
        if host.is_hosted() {
            app::ask(Ask::Language);
        } else if let Some(panel) = &self.open {
            held(panel).draw();
        }
        let settings = self.settings(host);
        host.remote().settings(settings);
    }

    fn settings_open(&mut self, _: Option<RecordOutcome>, _: &[u8], _: &mut Host) {
        self.untold.store(false, Ordering::Relaxed);
    }

    fn settings(&mut self, host: &mut Host) -> Page {
        let folder = Folder::new(host.data_dir());
        page::page(&folder, self.untold.load(Ordering::Relaxed))
    }

    fn changed(&mut self, id: &str, _: Value, host: &mut Host) -> Result<(), String> {
        match id {
            page::SIGN_OUT => self.sign_out(host),
            _ => Ok(()),
        }
    }

    fn quit(&mut self, host: &mut Host) {
        // Mostly it takes no longer than the person takes to leave.
        if let Some(telling) = self.telling.take() {
            let _ = telling.recv_timeout(LAST);
        }
        match host.is_hosted() {
            true => app::end(),
            false => self.close(),
        }
    }
}
