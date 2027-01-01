//! How a person signs in, for whoever draws it: the Home Assistants there are, one of them asked, the person in their browser,
//! or a token they made. It works on threads of its own, and wakes who looks when there is something new.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use lang::Text;

use crate::address::Address;
use crate::kept::{Account, Key};
use crate::link;
use crate::login::{Failed, Login, Seen, PATIENCE};
use crate::net::Trouble;

pub const EXAMPLE: Text = Text::new(
    "例如 192.168.1.10:8123 或 https://ha.example.com",
    "For example, 192.168.1.10:8123 or https://ha.example.com",
);
const UNREAD: Text = Text::new(
    "看不懂这个地址，例如 192.168.1.10:8123 或 https://ha.example.com",
    "That isn’t an address. Try one like 192.168.1.10:8123 or https://ha.example.com",
);

/// What it needs of the computer.
#[derive(Clone)]
pub struct Ways {
    /// Those in the local network, on the thread that asks.
    pub find: Arc<dyn Fn() -> Vec<Seen> + Send + Sync>,
    pub browse: Arc<dyn Fn(&str) -> bool + Send + Sync>,
}

/// What it waits for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Waits {
    #[default]
    Nothing,
    /// Home Assistant's answer.
    Answer,
    /// The person, who is in the browser with this page.
    Person(String),
}

#[derive(Default)]
pub struct State {
    /// None while it looks for them.
    pub seen: Option<Vec<Seen>>,
    pub waits: Waits,
    pub wrong: Option<Text>,
    came: Option<Account>,
    /// What was given up says nothing any more.
    turn: u64,
    /// Nor does a look that another one came after.
    looks: u64,
}

struct Shared {
    state: Mutex<State>,
    wake: Box<dyn Fn() + Send + Sync>,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_on(&self, turn: u64) -> bool {
        self.state().turn == turn
    }

    /// Changes it for who is still at it. Whether they are.
    fn change(&self, turn: u64, how: impl FnOnce(&mut State)) -> bool {
        let mut state = self.state();
        if state.turn != turn {
            return false;
        }
        how(&mut state);
        drop(state);
        (self.wake)();
        true
    }

    fn end(&self, turn: u64, end: Result<Account, Text>) {
        self.change(turn, |state| {
            state.waits = Waits::Nothing;
            match end {
                Ok(account) => state.came = Some(account),
                Err(wrong) => state.wrong = Some(wrong),
            }
        });
    }
}

/// Dropped, it gives up.
pub struct SignIn {
    shared: Arc<Shared>,
    ways: Ways,
}

impl SignIn {
    /// `wake` is called on any thread, and is not to look there and then.
    pub fn new(ways: Ways, wake: impl Fn() + Send + Sync + 'static) -> SignIn {
        let shared = Arc::new(Shared {
            state: Mutex::default(),
            wake: Box::new(wake),
        });
        SignIn { shared, ways }
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        self.shared.state()
    }

    pub fn is_waiting(&self) -> bool {
        self.state().waits != Waits::Nothing
    }

    /// Looks around in the local network.
    pub fn look(&self) {
        let own = {
            let mut state = self.state();
            state.seen = None;
            state.looks += 1;
            state.looks
        };
        let (shared, find) = (self.shared.clone(), self.ways.find.clone());
        std::thread::spawn(move || {
            let seen = find();
            let mut state = shared.state();
            if state.looks != own {
                return;
            }
            state.seen = Some(seen);
            drop(state);
            (shared.wake)();
        });
    }

    pub fn wrong(&self, why: Option<Text>) {
        self.state().wrong = why;
    }

    /// The account of who has signed in, once.
    pub fn take(&self) -> Option<Account> {
        self.state().came.take()
    }

    pub fn give_up(&self) {
        let mut state = self.state();
        state.turn += 1;
        (state.waits, state.came) = Default::default();
    }

    fn begin(&self) -> u64 {
        self.give_up();
        let mut state = self.state();
        (state.waits, state.wrong) = (Waits::Answer, None);
        state.turn
    }

    /// Has the person sign in there with their browser.
    pub fn to(&self, address: Address) {
        let turn = self.begin();
        let (shared, browse) = (self.shared.clone(), self.ways.browse.clone());
        std::thread::spawn(move || {
            let login = match Login::new(address) {
                Ok(login) => login,
                Err(failed) => return shared.end(turn, Err(failed.says())),
            };
            let page = login.page.clone();
            if !shared.is_on(turn) {
                return;
            }
            let shown = browse(&page);
            let on = shared.change(turn, |state| {
                if !shown {
                    state.wrong = Some(Text::new(
                        "没能打开浏览器，请复制网址自己打开",
                        "Couldn’t open your browser. Copy the address and open it yourself",
                    ));
                }
                state.waits = Waits::Person(page);
            });
            if !on {
                return;
            }
            match login.finish(PATIENCE, || !shared.is_on(turn)) {
                Err(Failed::Stopped) => {}
                came => shared.end(turn, came.map_err(Failed::says)),
            }
        });
    }

    /// Signs in with a token the person made.
    pub fn with_token(&self, address: &str, token: &str) {
        let address = match read(address) {
            Ok(address) => address,
            Err(wrong) => return self.wrong(Some(wrong)),
        };
        let token = token.trim().to_owned();
        if !is_token(&token) {
            return self.wrong(Some(Text::new(
                "这不是一个长期访问令牌，请整段复制再贴上",
                "That isn’t a long-lived access token. Copy all of it and paste it again",
            )));
        }
        let turn = self.begin();
        let shared = self.shared.clone();
        std::thread::spawn(move || {
            let key = Key::Made(token);
            let account = Account { address, key };
            let came = match link::check(&account) {
                Ok(()) => Ok(account),
                Err(Trouble::SignedOut) => Err(Text::new(
                    "Home Assistant 没有接受这个令牌",
                    "Home Assistant didn’t accept this token",
                )),
                Err(trouble) => Err(trouble.says()),
            };
            shared.end(turn, came);
        });
    }
}

impl Drop for SignIn {
    fn drop(&mut self) {
        self.give_up();
    }
}

/// The address a person wrote, or what to tell them.
pub fn read(address: &str) -> Result<Address, Text> {
    Address::read(address).ok_or(UNREAD)
}

fn is_token(text: &str) -> bool {
    text.len() >= 20 && !text.contains(char::is_whitespace)
}

/// Whether it looks like a token that was pasted where it can be read: it is not to be shown once more.
pub fn is_secret(text: &str) -> bool {
    let text = text.trim();
    let of_token = |c: char| c.is_ascii_alphanumeric() || ['.', '-', '_'].contains(&c);
    text.starts_with("eyJ") || text.len() >= 100 && text.chars().all(of_token)
}

#[cfg(test)]
pub mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::house::{House, CODE, MADE};
    use crate::login::tests::{back, visit};

    /// A computer with `seen` around it, whose browser signs in at `house` at once.
    pub fn ways(seen: Vec<Seen>, house: Option<House>) -> (Ways, Arc<Mutex<Vec<String>>>) {
        let browsed = Arc::new(Mutex::new(Vec::new()));
        let own = browsed.clone();
        let browse = move |page: &str| {
            own.lock().unwrap().push(page.into());
            if let Some(house) = &house {
                let back = back(house, page, CODE);
                std::thread::spawn(move || visit(&back));
            }
            true
        };
        let ways = Ways {
            find: Arc::new(move || seen.clone()),
            browse: Arc::new(browse),
        };
        (ways, browsed)
    }

    pub fn until(sign_in: &SignIn, what: impl Fn(&State) -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !what(&sign_in.state()) {
            assert!(Instant::now() < end, "it did not come to that");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_person_signs_in_with_the_browser() {
        let house = House::new();
        let (ways, browsed) = ways(Vec::new(), Some(house.clone()));
        let sign_in = SignIn::new(ways, || ());
        sign_in.look();
        until(&sign_in, |s| s.seen.is_some());
        sign_in.to(house.address.clone());
        until(&sign_in, |s| s.came.is_some());
        assert!(!sign_in.is_waiting() && browsed.lock().unwrap().len() == 1);
        assert!(sign_in.take().unwrap().address == house.address);
        assert!(sign_in.take().is_none(), "once");
    }

    #[test]
    fn the_last_look_is_the_one_that_counts() {
        let (go, waits) = std::sync::mpsc::channel::<()>();
        let (begun, begins) = std::sync::mpsc::channel::<()>();
        let (done, slow) = std::sync::mpsc::channel::<()>();
        let first = Mutex::new(Some((begun, waits, done)));
        let seen = |name: &str| Seen {
            name: name.into(),
            address: Address::read("192.168.1.10").unwrap(),
        };
        let mut ways = ways(Vec::new(), None).0;
        ways.find = Arc::new(move || {
            let Some((begun, waits, _done)) = first.lock().unwrap().take() else {
                return vec![seen("new")];
            };
            begun.send(()).unwrap();
            let _ = waits.recv();
            vec![seen("old")]
        });
        let name = |s: &State| s.seen.as_ref().map(|all| all[0].name.clone());
        let sign_in = SignIn::new(ways, || ());
        sign_in.look();
        begins.recv().unwrap();
        sign_in.look();
        until(&sign_in, |s| name(s).is_some());
        drop(go);
        let _ = slow.recv();
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(name(&sign_in.state()).as_deref(), Some("new"));
    }

    #[test]
    fn what_was_given_up_comes_to_nothing() {
        let house = House::new();
        let (ways, browsed) = ways(Vec::new(), None);
        let sign_in = SignIn::new(ways, || ());
        sign_in.to(house.address.clone());
        until(&sign_in, |s| matches!(s.waits, Waits::Person(_)));
        sign_in.give_up();
        assert!(!sign_in.is_waiting());
        let page = browsed.lock().unwrap()[0].clone();
        let back = back(&house, &page, CODE);
        // Nobody listens there any more, or it is not taken.
        let _ = std::panic::catch_unwind(|| visit(&back));
        std::thread::sleep(Duration::from_millis(200));
        assert!(sign_in.take().is_none() && sign_in.state().wrong.is_none());
    }

    #[test]
    fn a_token_is_tried_before_it_is_taken() {
        let house = House::new();
        let sign_in = SignIn::new(ways(Vec::new(), None).0, || ());
        let wrong = |address: &str, token: &str| {
            sign_in.with_token(address, token);
            until(&sign_in, |s| s.waits == Waits::Nothing);
            sign_in.state().wrong.map_or("", Text::s).to_owned()
        };
        let address = house.address.to_string();
        assert!(wrong("家", "x").contains("看不懂这个地址"));
        assert!(wrong(&address, "短").contains("不是一个长期访问令牌"));
        assert!(wrong(&address, &"x".repeat(180)).contains("没有接受"));
        let made = MADE.replace(' ', "-");
        house.state().made = Some(made.clone());
        assert_eq!(wrong(&address, &format!("{made}\r\n")), "");
        assert!(sign_in.take().unwrap().key == Key::Made(made));
    }

    #[test]
    fn a_token_is_known_from_an_address() {
        assert!(is_secret(" eyJhbGciOi.abc") && is_secret(&"aB3-".repeat(45)));
        assert!(!is_secret("https://ha.example.com:8123/lovelace") && !is_secret("客厅灯"));
    }
}
