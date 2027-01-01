//! Signing in: the person does it in their browser, on Home Assistant's own page, and this program never sees the password.
//! Home Assistant sends the browser back to an address of this computer that is there for as long as that takes (OAuth 2
//! with PKCE; for Home Assistant a program is an address, and one of the computer the browser is on is good).

use std::io::{BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{channel, Sender};
use std::time::{Duration, Instant};

use lang::{tr, Text};
use ring::digest::{digest, SHA256};
use serde::Deserialize;
use serde_json::Value;

use crate::address::Address;
use crate::http::{ask, asked, head, query};
use crate::kept::{Account, Key};
use crate::net::Trouble;
use crate::random;
use crate::socket::{self, url_base64};
use crate::win::{self, Told};

/// As long as a person may take to find their password.
pub const PATIENCE: Duration = Duration::from_secs(10 * 60);
/// How often it looks whether it is to stop.
const LOOK: Duration = Duration::from_millis(50);
/// For the browser to say what it wants.
const SAID: Duration = Duration::from_secs(5);
/// For a Home Assistant to be heard of in the local network, and for it to greet.
const HEARD: Duration = Duration::from_millis(1500);
const GREETED: Duration = Duration::from_millis(2500);
const USUAL: &str = "homeassistant.local";
const BACK: &str = "/done";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failed {
    To(Trouble),
    /// This computer gives no port.
    Port,
    /// Home Assistant did not take what it gave the browser.
    Refused,
    /// Nobody came back in time.
    Late,
    Stopped,
}

impl Failed {
    pub fn says(self) -> Text {
        match self {
            Failed::To(trouble) => trouble.says(),
            Failed::Port => Text::new(
                "这台电脑没有空的端口可以接收登录结果",
                "This PC has no free port to receive the sign-in",
            ),
            Failed::Refused => Text::new(
                "Home Assistant 没有接受这次登录，请再试一次",
                "Home Assistant didn’t accept this sign-in. Try again",
            ),
            Failed::Late => Text::new(
                "等了十分钟没有登录，请再试一次",
                "Nobody signed in within 10 minutes. Try again",
            ),
            Failed::Stopped => Text::new("已取消", "Canceled"),
        }
    }
}

impl From<Trouble> for Failed {
    fn from(trouble: Trouble) -> Failed {
        Failed::To(trouble)
    }
}

/// The version of the Home Assistant there, which greets everybody with it.
pub fn greeting(address: &Address) -> Result<String, Trouble> {
    let (sender, mut receiver) = socket::connect(address)?;
    let said = receiver.awaited()?;
    sender.close();
    let said: Value = serde_json::from_slice(&said).map_err(|_| Trouble::Other)?;
    match (said["type"].as_str(), said["ha_version"].as_str()) {
        (Some("auth_required"), Some(version)) => Ok(version.into()),
        _ => Err(Trouble::Other),
    }
}

/// A Home Assistant in the local network.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    /// What the person calls the house.
    pub name: String,
    pub address: Address,
}

/// Those in the local network that greet this computer.
pub fn find() -> Vec<Seen> {
    // One in a container may say nothing but the addresses inside of it. By its usual name it is found all the same.
    let usual = std::thread::spawn(|| {
        let address = Address::read(USUAL)?;
        greeting(&address).is_ok().then_some(address)
    });
    let told = win::look(HEARD);
    let seen = greeted(&told);
    if !seen.is_empty() {
        return seen;
    }
    let name = match &told[..] {
        [one] => one.name.clone(),
        _ => "Home Assistant".into(),
    };
    let usual = usual.join().ok().flatten();
    let seen = usual.map(|address| Seen { name, address });
    seen.into_iter().collect()
}

fn greeted(told: &[Told]) -> Vec<Seen> {
    let (tx, greeted) = channel();
    for (house, told) in told.iter().enumerate() {
        let ips = told
            .ips
            .iter()
            .map(|ip| format!("http://{ip}:{}", told.port));
        let places = told.own.iter().cloned().chain(ips);
        for (rank, place) in places.enumerate() {
            let Some(address) = Address::read(&place) else {
                continue;
            };
            let tx = tx.clone();
            // That something takes the connection says nothing: with a VPN there may be somebody at every address.
            std::thread::spawn(move || {
                if greeting(&address).is_ok() {
                    let _ = tx.send((house, rank, address));
                }
            });
        }
    }
    drop(tx);
    let end = Instant::now() + GREETED;
    let mut all = Vec::new();
    while let Ok(one) = greeted.recv_timeout(end.saturating_duration_since(Instant::now())) {
        all.push(one);
    }
    all.sort_by_key(|(house, rank, _)| (*house, *rank));
    all.dedup_by_key(|(house, ..)| *house);
    let seen = all.into_iter().map(|(house, _, address)| Seen {
        name: told[house].name.clone(),
        address,
    });
    seen.collect()
}

/// One sign-in, from its page to its end.
pub struct Login {
    address: Address,
    listener: TcpListener,
    /// What this program is called there.
    client: String,
    /// Comes back with the answer, which is then one to this question.
    state: String,
    /// Only who asked knows it, so nobody else can use the answer. An older Home Assistant does not ask for it.
    secret: Option<String>,
    /// Where the person signs in.
    pub page: String,
}

impl Login {
    /// Sees that there is a Home Assistant, and makes all ready for the browser.
    pub fn new(address: Address) -> Result<Login, Failed> {
        greeting(&address)?;
        let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|_| Failed::Port)?;
        listener.set_nonblocking(true).map_err(|_| Failed::Port)?;
        let port = listener.local_addr().map_err(|_| Failed::Port)?.port();
        let client = format!("http://127.0.0.1:{port}/");
        let back = format!("http://127.0.0.1:{port}{BACK}");
        let state = url_base64(&random::<16>());
        let secret = asks_for_secret(&address).then(|| url_base64(&random::<32>()));
        let mut pairs = vec![
            ("response_type", "code"),
            ("client_id", &client),
            ("redirect_uri", &back),
            ("state", &state),
        ];
        let sum = secret
            .as_ref()
            .map(|s| url_base64(digest(&SHA256, s.as_bytes()).as_ref()));
        if let Some(sum) = &sum {
            pairs.push(("code_challenge", sum));
            pairs.push(("code_challenge_method", "S256"));
        }
        let page = format!("{address}/auth/authorize?{}", query(&pairs));
        Ok(Login {
            address,
            listener,
            client,
            state,
            secret,
            page,
        })
    }

    /// Waits for the browser to come back, and makes an account of what it brings. The browser is told how it went.
    pub fn finish(self, patience: Duration, stop: impl Fn() -> bool) -> Result<Account, Failed> {
        let end = Instant::now() + patience;
        let (tx, came) = channel();
        loop {
            // A browser opens connections it may never use: each is waited for on its own.
            if let Ok((stream, _)) = self.listener.accept() {
                let (tx, state) = (tx.clone(), self.state.clone());
                std::thread::spawn(move || hear(stream, &state, &tx));
                continue;
            }
            if let Ok((code, stream)) = came.recv_timeout(LOOK) {
                let account = self.exchange(&code);
                match &account {
                    Ok(_) => tell(
                        stream,
                        200,
                        tr!("已登录", "You’re Signed In"),
                        tr!(
                            "可以关掉这一页，回到 FinalTools。",
                            "You can close this page and return to FinalTools."
                        ),
                    ),
                    Err(e) => tell(
                        stream,
                        502,
                        tr!("没有登录成功", "Couldn’t Sign In"),
                        &e.says(),
                    ),
                }
                return account;
            }
            if stop() {
                return Err(Failed::Stopped);
            }
            if Instant::now() >= end {
                return Err(Failed::Late);
            }
        }
    }

    fn exchange(&self, code: &str) -> Result<Account, Failed> {
        let mut form = vec![
            ("grant_type", "authorization_code"),
            ("code", code),
            ("client_id", &self.client),
        ];
        if let Some(secret) = &self.secret {
            form.push(("code_verifier", secret));
        }
        let given = tokens(&self.address, &form)?.ok_or(Failed::Refused)?;
        let token = given.refresh_token.ok_or(Failed::Refused)?;
        let client = self.client.clone();
        Ok(Account {
            address: self.address.clone(),
            key: Key::Refresh { token, client },
        })
    }
}

/// Whether this Home Assistant knows PKCE: one that does not refuses who brings the secret all the same.
fn asks_for_secret(address: &Address) -> bool {
    let said = ask(address, "/.well-known/oauth-authorization-server", None);
    let Ok((200, body)) = said else { return false };
    let said: Value = serde_json::from_slice(&body).unwrap_or_default();
    let ways = said["code_challenge_methods_supported"].as_array();
    ways.is_some_and(|w| w.iter().any(|w| w == "S256"))
}

/// Reads what one connection of the browser wants. The code goes to `tx`, with the connection to answer on.
fn hear(stream: TcpStream, state: &str, tx: &Sender<(String, TcpStream)>) {
    let ready = stream
        .set_nonblocking(false)
        .and_then(|()| stream.set_read_timeout(Some(SAID)))
        .and_then(|()| stream.set_write_timeout(Some(SAID)));
    if ready.is_err() {
        return;
    }
    let Ok(head) = head(&mut BufReader::new(&stream)) else {
        return;
    };
    let mut parts = head[0].split(' ');
    let (method, target) = (parts.next(), parts.next().unwrap_or_default());
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if method != Some("GET") || path != BACK {
        return tell(stream, 404, tr!("没有这一页", "Page Not Found"), "");
    }
    match asked(query, "code") {
        Some(code) if asked(query, "state").as_deref() == Some(state) => {
            let _ = tx.send((code, stream));
        }
        _ => tell(
            stream,
            400,
            tr!("没有登录成功", "Couldn’t Sign In"),
            tr!(
                "这不是刚才那次登录，请回到 FinalTools 再试一次。",
                "This isn’t the sign-in you just started. Return to FinalTools and try again."
            ),
        ),
    }
}

/// A page of this program's own words.
fn tell(mut stream: TcpStream, status: u16, title: &str, text: &str) {
    let page = format!(
        "<!DOCTYPE html><html lang=\"{}\"><meta charset=\"utf-8\"><title>{title}</title>\
         <meta name=\"color-scheme\" content=\"light dark\"><body style=\"font:16px system-ui;\
         display:grid;place-content:center;height:90vh;text-align:center\"><h1>{title}</h1><p>{text}",
        lang::tag()
    );
    let head = format!(
        "HTTP/1.1 {status} \r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n",
        page.len()
    );
    let _ = stream.write_all((head + &page).as_bytes());
}

#[derive(Deserialize)]
struct Tokens {
    access_token: String,
    refresh_token: Option<String>,
}

/// None when Home Assistant says no.
fn tokens(address: &Address, form: &[(&str, &str)]) -> Result<Option<Tokens>, Trouble> {
    match ask(address, "/auth/token", Some(form))? {
        (200, body) => match serde_json::from_slice(&body) {
            Ok(tokens) => Ok(Some(tokens)),
            Err(_) => Err(Trouble::Other),
        },
        (400 | 401 | 403, _) => Ok(None),
        // What stands before it says that it is not there.
        (500.., _) => Err(Trouble::Silent),
        _ => Err(Trouble::Other),
    }
}

/// What opens a connection now. `SignedOut` when the sign-in is over.
pub fn token(account: &Account) -> Result<String, Trouble> {
    match &account.key {
        Key::Made(token) => Ok(token.clone()),
        Key::Refresh { token, client } => {
            let form = [
                ("grant_type", "refresh_token"),
                ("refresh_token", token),
                ("client_id", client),
            ];
            let given = tokens(&account.address, &form)?;
            Ok(given.ok_or(Trouble::SignedOut)?.access_token)
        }
    }
}

/// Tells Home Assistant that the sign-in is over. One the person made is theirs to take back.
pub fn sign_out(account: &Account) -> Result<(), Trouble> {
    let Key::Refresh { token, .. } = &account.key else {
        return Ok(());
    };
    // The path of its own is a newer one; this one is known to all.
    let form = [("token", token.as_str()), ("action", "revoke")];
    match ask(&account.address, "/auth/token", Some(&form))?.0 {
        200..=299 => Ok(()),
        500.. => Err(Trouble::Silent),
        _ => Err(Trouble::Other),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::house::{House, ACCESS, CODE, MADE, REFRESH};
    use std::io::Read;

    /// What a browser gets from an address of this computer.
    pub fn visit(url: &str) -> String {
        let rest = url.strip_prefix("http://").unwrap();
        let (place, path) = rest.split_once('/').unwrap();
        let mut stream = TcpStream::connect(place).unwrap();
        write!(stream, "GET /{path} HTTP/1.1\r\nHost: {place}\r\n\r\n").unwrap();
        let mut page = String::new();
        stream.read_to_string(&mut page).unwrap();
        page
    }

    pub(crate) fn of(page: &str, name: &str) -> Option<String> {
        asked(page.split_once('?').unwrap().1, name)
    }

    /// Where Home Assistant sends the browser when the person has signed in at `page`.
    pub fn back(house: &House, page: &str, code: &str) -> String {
        house.state().challenge = of(page, "code_challenge");
        let state = of(page, "state").unwrap();
        let back = of(page, "redirect_uri").unwrap();
        format!("{back}?{}", query(&[("code", code), ("state", &state)]))
    }

    #[test]
    fn a_person_signs_in_with_an_old_and_a_new_home_assistant() {
        for modern in [true, false] {
            let house = House::new();
            house.state().modern = modern;
            let login = Login::new(house.address.clone()).unwrap();
            let page = login.page.clone();
            assert!(page.starts_with(&format!("{}/auth/authorize?", house.address)));
            assert_eq!(of(&page, "code_challenge").is_some(), modern);
            // Home Assistant takes an address that begins as the program's own does.
            let client = of(&page, "client_id").unwrap();
            assert!(of(&page, "redirect_uri").unwrap().starts_with(&client));
            let waiting = std::thread::spawn(move || login.finish(PATIENCE, || false));
            // A browser may open one more than it needs, and asks for the page's icon.
            let _idle = TcpStream::connect(client[7..].trim_end_matches('/')).unwrap();
            assert!(visit(&format!("{client}favicon.ico")).contains("404"));
            let wrong = back(&house, &page, CODE).replace("state=", "state=x");
            assert!(visit(&wrong).contains(tr!("没有登录成功", "Couldn’t Sign In")));
            assert!(visit(&back(&house, &page, CODE)).contains(tr!("已登录", "You’re Signed In")));
            let account = waiting.join().unwrap().unwrap();
            let token = REFRESH.into();
            assert!(account.key == Key::Refresh { token, client });
            assert_eq!(super::token(&account).unwrap(), ACCESS);
            sign_out(&account).unwrap();
            assert_eq!(super::token(&account), Err(Trouble::SignedOut));
        }
    }

    #[test]
    fn a_sign_in_that_comes_to_nothing_says_why() {
        let house = House::new();
        let login = || Login::new(house.address.clone()).unwrap();
        let soon = Duration::from_millis(100);
        assert_eq!(login().finish(soon, || false), Err(Failed::Late));
        assert_eq!(login().finish(PATIENCE, || true), Err(Failed::Stopped));
        let refused = login();
        let page = refused.page.clone();
        let waiting = std::thread::spawn(move || refused.finish(PATIENCE, || false));
        assert!(visit(&back(&house, &page, "another"))
            .contains(tr!("没有登录成功", "Couldn’t Sign In")));
        assert_eq!(waiting.join().unwrap(), Err(Failed::Refused));
    }

    #[test]
    fn what_is_no_home_assistant_gets_no_browser() {
        let to = |port| Address::read(&format!("127.0.0.1:{port}")).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let _ = head(&mut BufReader::new(&stream));
                tell(stream, 200, "a page", "");
            }
        });
        let failed = |address| Login::new(address).err();
        assert_eq!(failed(to(port)), Some(Trouble::Other.into()));
        let free = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = free.local_addr().unwrap().port();
        drop(free);
        assert_eq!(failed(to(port)), Some(Trouble::Silent.into()));
        // Nothing is sent there, not even a question.
        let open = Address::read("http://8.8.8.8").unwrap();
        assert_eq!(failed(open), Some(Trouble::Open.into()));
    }

    #[test]
    fn a_server_that_starts_does_not_sign_anybody_out() {
        let house = House::new();
        house.state().broken = Some(502);
        assert_eq!(token(&house.account()), Err(Trouble::Silent));
        let mut account = house.account();
        account.key = Key::Made(MADE.into());
        assert_eq!(token(&account).unwrap(), MADE);
        assert_eq!(sign_out(&account), Ok(()));
        // And who it could not tell of the end is not said to be signed out there.
        assert_eq!(sign_out(&house.account()), Err(Trouble::Silent));
        house.state().broken = Some(403);
        assert_eq!(sign_out(&house.account()), Err(Trouble::Other));
        house.state().broken = None;
        assert_eq!(sign_out(&house.account()), Ok(()));
    }

    #[test]
    fn of_the_addresses_of_a_house_the_one_that_greets_is_taken() {
        let house = House::new();
        let deaf = TcpListener::bind("127.0.0.2:0").unwrap();
        let told = |name: &str, own: Option<String>, ips: &[[u8; 4]]| Told {
            name: name.into(),
            own,
            port: house.address.port,
            ips: ips.iter().map(|ip| (*ip).into()).collect(),
        };
        let nobody = format!("http://{}", deaf.local_addr().unwrap());
        let seen = greeted(&[
            told("家", Some(nobody), &[[127, 0, 0, 1]]),
            told("gone", None, &[]),
        ]);
        let (name, address) = ("家".into(), house.address.clone());
        assert_eq!(seen, [Seen { name, address }]);
    }

    #[test]
    #[ignore = "looks around in the local network"]
    fn a_home_assistant_is_seen() {
        println!("{:?}", find());
    }
}
