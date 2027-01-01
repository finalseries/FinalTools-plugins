//! The thread that speaks with Home Assistant as long as somebody looks: it signs in, keeps the [`Home`] as it is, has done
//! what the person wants, and comes back when the connection was lost. The panel and the window look at its [`View`], and
//! are woken when there is something new in it.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use lang::{tr, trf, Text};
use serde_json::{json, Value};

use crate::home::{Call, Dial, Entity, Home, What};
use crate::kept::Account;
use crate::login;
use crate::net::Trouble;
use crate::socket::{self, Receiver, Sender};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// For the first time, or again.
    Connecting,
    Ready,
    /// It tries again by itself, but for [`Trouble::SignedOut`].
    Not(Trouble),
}

/// Something to tell the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    /// Something did not work.
    Wrong(Text),
    /// Home Assistant did not do what was asked of this one, and said why or did not.
    Refused { name: String, why: Option<String> },
    /// Nor did Assist.
    NotDone(Option<String>),
    /// What Assist answered, if it was anything.
    Assist(Option<String>),
}

impl Said {
    pub fn is_wrong(&self) -> bool {
        !matches!(self, Said::Assist(_))
    }

    /// It in words, in the language in use. What Home Assistant said is as it said it.
    pub fn says(&self) -> String {
        let or = |why: &Option<String>| {
            why.clone()
                .unwrap_or_else(|| tr!("没有说明原因", "No reason was given").into())
        };
        match self {
            Said::Wrong(what) => what.to_string(),
            Said::Refused { name, why } => trf!(
                "{name}：没有执行，{}",
                "Couldn’t control {name}: {}",
                or(why)
            ),
            Said::NotDone(why) => {
                trf!(
                    "Assist 没有执行，{}",
                    "Assist couldn’t do this: {}",
                    or(why)
                )
            }
            Said::Assist(answer) => trf!(
                "Assist：{}",
                "Assist: {}",
                answer.as_deref().unwrap_or(tr!("好了", "Done"))
            ),
        }
    }
}

pub struct View {
    pub status: Status,
    /// As it was last heard of: it stays while there is no connection.
    pub home: Home,
    /// Whether anything was heard of the home yet.
    pub known: bool,
    /// What was asked and is not answered: the entities, and whether it is Assist.
    pub busy: Vec<String>,
    pub thinking: bool,
    said: Vec<Said>,
    /// What was just set and when, until the entity says how it is now: a slider is not to jump back meanwhile.
    set: Vec<(String, What, i32, Instant)>,
}

impl View {
    /// What can be set of an entity, as the person left it.
    pub fn dials(&self, entity: &Entity) -> Vec<Dial> {
        let mut dials = entity.dials();
        for dial in &mut dials {
            let own = |s: &&(String, What, i32, Instant)| s.0 == entity.id && s.1 == dial.what;
            if let Some((.., value, _)) = self.set.iter().find(own) {
                dial.value = *value;
            }
        }
        dials
    }

    /// It was not set: the slider is back where the entity is, unless it was set again since.
    fn unset(&mut self, when: Option<Instant>) {
        self.set.retain(|s| Some(s.3) != when);
    }

    /// What there is to tell, once.
    pub fn take_said(&mut self) -> Vec<Said> {
        std::mem::take(&mut self.said)
    }
}

/// How long things may take.
#[derive(Clone, Copy, Debug)]
pub struct Patience {
    /// How often it looks around when nothing comes.
    pub look: Duration,
    /// After this long without a word it asks whether Home Assistant is still there; sooner when something was asked.
    pub quiet: Duration,
    pub asked: Duration,
    /// For the answer to that.
    pub pong: Duration,
    /// How long what was set counts without a word of the entity.
    pub set: Duration,
    /// Before it tries again: the first time, and at most.
    pub again: Duration,
    pub most: Duration,
}

impl Default for Patience {
    fn default() -> Patience {
        Patience {
            look: Duration::from_secs(1),
            quiet: Duration::from_secs(30),
            asked: Duration::from_secs(2),
            pong: Duration::from_secs(6),
            set: Duration::from_secs(4),
            again: Duration::from_secs(1),
            most: Duration::from_secs(30),
        }
    }
}

enum Asked {
    Lists,
    Devices,
    Areas,
    /// With when it was set, if it is a slider's.
    Call(Call, Option<Instant>),
    Assist,
    /// Without which there is no house to be seen.
    Entities,
    /// Of which only a refusal would matter.
    Listen,
}

#[derive(Default)]
struct Line {
    sender: Option<Sender>,
    last: u64,
    open: HashMap<u64, Asked>,
    /// When the person last asked for something.
    since: Option<Instant>,
}

impl Line {
    fn ask(&mut self, kind: &str, more: Value, asked: Asked) -> bool {
        self.last += 1;
        let mut message = json!({"id": self.last, "type": kind});
        if let (Some(all), Value::Object(more)) = (message.as_object_mut(), more) {
            all.extend(more);
        }
        // It is there before the answer can be.
        self.open.insert(self.last, asked);
        let sent = self.sender.as_ref().map(|s| s.send(&message.to_string()));
        let sent = matches!(sent, Some(Ok(())));
        if !sent {
            self.open.remove(&self.last);
        }
        sent
    }
}

struct Shared {
    view: Mutex<View>,
    /// Never held together with the view by who waits for it.
    line: Mutex<Line>,
    /// Whether it is over, and whether it is to try now.
    signal: Mutex<(bool, bool)>,
    signalled: Condvar,
    wake: Box<dyn Fn() + Send + Sync>,
}

fn held<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    fn is_over(&self) -> bool {
        held(&self.signal).0
    }

    /// Changes the view, and tells who looks.
    fn change(&self, how: impl FnOnce(&mut View)) {
        self.change_if(|view| {
            how(view);
            true
        });
    }

    fn change_if(&self, how: impl FnOnce(&mut View) -> bool) {
        let mut view = held(&self.view);
        let changed = how(&mut view);
        let line = held(&self.line);
        // An order may already be on the line but not yet in the view, or vice versa.
        if !changed && line.since.is_none() && view.busy.is_empty() && !view.thinking {
            return;
        }
        view.busy.clear();
        view.thinking = false;
        for asked in line.open.values() {
            match asked {
                Asked::Call(call, _) => view.busy.push(call.entity.clone()),
                Asked::Assist => view.thinking = true,
                _ => {}
            }
        }
        drop((view, line));
        (self.wake)();
    }

    /// What was set so long ago counts no more, whether or not anything else happens.
    fn unset_old(&self, wait: Duration) {
        let is_old = |s: &(String, What, i32, Instant)| s.3.elapsed() >= wait;
        if held(&self.view).set.iter().any(is_old) {
            self.change(|view| view.set.retain(|s| !is_old(s)));
        }
    }

    fn sleep(&self, wait: Duration) {
        let mut signal = held(&self.signal);
        if *signal == (false, false) {
            let woken = self
                .signalled
                .wait_timeout_while(signal, wait, |s| *s == (false, false));
            signal = woken.unwrap_or_else(PoisonError::into_inner).0;
        }
        signal.1 = false;
    }
}

/// The connection. It ends when this is dropped.
pub struct Link {
    shared: Arc<Shared>,
}

impl Link {
    /// `wake` is called on another thread whenever the view is new; it is not to look at it there and then.
    pub fn new(
        account: Account,
        patience: Patience,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Link {
        let view = View {
            status: Status::Connecting,
            home: Home::default(),
            known: false,
            busy: Vec::new(),
            thinking: false,
            said: Vec::new(),
            set: Vec::new(),
        };
        let shared = Arc::new(Shared {
            view: Mutex::new(view),
            line: Mutex::default(),
            signal: Mutex::default(),
            signalled: Condvar::new(),
            wake: Box::new(wake),
        });
        let own = shared.clone();
        std::thread::spawn(move || work(&own, &account, patience));
        Link { shared }
    }

    pub fn view(&self) -> MutexGuard<'_, View> {
        held(&self.shared.view)
    }

    /// Tries now, and not when it would have.
    pub fn retry(&self) {
        held(&self.shared.signal).1 = true;
        self.shared.signalled.notify_all();
    }

    /// Has it done. Whether it was, the state of the entity tells.
    pub fn call(&self, call: Call) {
        self.order(call, None);
    }

    fn order(&self, call: Call, set: Option<Instant>) {
        let more = json!({
            "domain": call.domain,
            "service": call.service,
            "service_data": call.data,
            "target": {"entity_id": call.entity},
        });
        self.ask("call_service", more, Asked::Call(call, set));
    }

    /// Sets what an entity can be set to.
    pub fn dial(&self, entity: &str, what: What, value: i32) {
        let now = Instant::now();
        let call = {
            let mut view = self.view();
            let found = view.home.get(entity);
            let Some(call) = found.and_then(|e| e.dial(what, value)) else {
                return;
            };
            view.set.retain(|s| s.0 != entity || s.1 != what);
            view.set.push((entity.into(), what, value, now));
            call
        };
        self.order(call, Some(now));
    }

    /// Gives a sentence to Assist.
    pub fn say(&self, sentence: &str) {
        let more = json!({"text": sentence});
        self.ask("conversation/process", more, Asked::Assist);
    }

    fn ask(&self, kind: &str, more: Value, asked: Asked) {
        let set = match &asked {
            Asked::Call(_, set) => *set,
            _ => None,
        };
        let sent = {
            let mut line = held(&self.shared.line);
            let sent = line.ask(kind, more, asked);
            if sent {
                line.since.get_or_insert_with(Instant::now);
            }
            sent
        };
        self.shared.change(|view| {
            if !sent {
                let why = Text::new(
                    "没有连上 Home Assistant，没有执行",
                    "Not connected to Home Assistant, so nothing was done",
                );
                view.said.push(Said::Wrong(why));
                view.unset(set);
            }
        });
        if !sent {
            self.retry();
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        // Signal the worker without waiting for a pending lookup to finish.
        held(&self.shared.signal).0 = true;
        self.shared.signalled.notify_all();
        if let Some(sender) = held(&self.shared.line).sender.take() {
            sender.close();
        }
    }
}

fn work(shared: &Shared, account: &Account, patience: Patience) {
    let mut wait = patience.again;
    while !shared.is_over() {
        let trouble = match visit(shared, account, patience) {
            // It was there: the next try is a first one.
            (true, trouble) => {
                wait = patience.again;
                trouble
            }
            (false, trouble) => trouble,
        };
        if shared.is_over() {
            return;
        }
        let lost = {
            let mut line = held(&shared.line);
            line.sender = None;
            line.since = None;
            std::mem::take(&mut line.open)
                .into_values()
                .any(|a| matches!(a, Asked::Call(..) | Asked::Assist))
        };
        shared.change(|view| {
            view.status = Status::Not(trouble);
            view.set.clear();
            if lost {
                let why = Text::new(
                    "连接断了，不知道有没有执行，看看设备的状态",
                    "The connection was lost, so this may not have been done. Check the device",
                );
                view.said.push(Said::Wrong(why));
            }
        });
        if trouble == Trouble::SignedOut {
            return;
        }
        shared.sleep(wait);
        wait = (wait * 2).min(patience.most);
    }
}

/// One connection, from its beginning to its end: whether it came to be ready, and why it ended.
fn visit(shared: &Shared, account: &Account, patience: Patience) -> (bool, Trouble) {
    let mut receiver = match enter(shared, account) {
        Ok(receiver) => receiver,
        Err(trouble) => return (false, trouble),
    };
    let mut ready = false;
    let trouble = listen(shared, &mut receiver, patience, &mut ready);
    (ready, trouble.err().unwrap_or(Trouble::Lost))
}

fn read(message: &[u8]) -> Result<Value, Trouble> {
    serde_json::from_slice(message).map_err(|_| Trouble::Other)
}

/// A connection on which Home Assistant knows who it is.
fn open(account: &Account) -> Result<(Sender, Receiver), Trouble> {
    let token = login::token(account)?;
    let (sender, mut receiver) = socket::connect(&account.address)?;
    if read(&receiver.awaited()?)?["type"] != "auth_required" {
        return Err(Trouble::Other);
    }
    let auth = json!({"type": "auth", "access_token": token});
    sender.send(&auth.to_string())?;
    match read(&receiver.awaited()?)?["type"].as_str() {
        Some("auth_ok") => Ok((sender, receiver)),
        Some("auth_invalid") => Err(Trouble::SignedOut),
        _ => Err(Trouble::Other),
    }
}

/// Whether Home Assistant lets this account in.
pub fn check(account: &Account) -> Result<(), Trouble> {
    open(account).map(|(sender, _)| sender.close())
}

fn enter(shared: &Shared, account: &Account) -> Result<Receiver, Trouble> {
    let (sender, receiver) = open(account)?;
    let mut line = held(&shared.line);
    *line = Line {
        sender: Some(sender.clone()),
        ..Line::default()
    };
    // Each of them first, since the states are to be shown in their places.
    for (_, one) in RENEWED {
        list(&mut line, one);
    }
    for (event, _) in RENEWED {
        let more = json!({"event_type": event});
        line.ask("subscribe_events", more, Asked::Listen);
    }
    line.ask("subscribe_entities", json!({}), Asked::Entities);
    drop(line);
    if shared.is_over() {
        sender.close();
    }
    Ok(receiver)
}

#[derive(Clone, Copy, PartialEq)]
enum List {
    Entities,
    Devices,
    Areas,
}

/// What says that a list is another one now.
const RENEWED: [(&str, List); 3] = [
    ("entity_registry_updated", List::Entities),
    ("device_registry_updated", List::Devices),
    ("area_registry_updated", List::Areas),
];

fn list(line: &mut Line, which: List) {
    let (kind, asked) = match which {
        List::Entities => ("config/entity_registry/list_for_display", Asked::Lists),
        List::Devices => ("config/device_registry/list", Asked::Devices),
        List::Areas => ("config/area_registry/list", Asked::Areas),
    };
    line.ask(kind, json!({}), asked);
}

fn listen(
    shared: &Shared,
    receiver: &mut Receiver,
    patience: Patience,
    ready: &mut bool,
) -> Result<(), Trouble> {
    let mut heard = Instant::now();
    let mut pinged: Option<Instant> = None;
    // The first event has all there is, and what was before is not to be mixed with it.
    let mut first = true;
    loop {
        if shared.is_over() {
            return Ok(());
        }
        shared.unset_old(patience.set);
        match receiver.waits(patience.look) {
            Ok(true) => {}
            Ok(false) => {
                let mut line = held(&shared.line);
                let asked = line.since.is_some_and(|s| s.elapsed() > patience.asked);
                let quiet = heard.elapsed();
                if pinged.is_some_and(|p| p.elapsed() > patience.pong) {
                    return Err(Trouble::Lost);
                }
                let due = quiet > patience.quiet || asked && quiet > patience.asked;
                if due && pinged.is_none() {
                    pinged = Some(Instant::now());
                    line.ask("ping", json!({}), Asked::Listen);
                }
                continue;
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        }
        let message = receiver.message()?;
        // Whoever answers for Home Assistant may still give signs of life when it itself does not.
        let Some(message) = message else { continue };
        heard = Instant::now();
        pinged = None;
        let message = read(&message)?;
        let id = message["id"].as_u64().unwrap_or_default();
        match message["type"].as_str() {
            Some("event") => {
                let event = &message["event"];
                let which = RENEWED.iter().find(|(e, _)| event["event_type"] == *e);
                if let Some((_, which)) = which {
                    list(&mut held(&shared.line), *which);
                    continue;
                }
                let begins = std::mem::take(&mut first);
                *ready = true;
                shared.change_if(|view| {
                    if begins {
                        view.home.clear();
                    }
                    let changed = view.home.apply_event(event);
                    let pending = view.set.len();
                    view.set.retain(|s| {
                        let of = |what: &str| !event[what][&s.0].is_null();
                        !of("a") && !of("c")
                    });
                    view.known = true;
                    view.status = Status::Ready;
                    begins || changed || view.set.len() != pending
                });
            }
            Some("result") => {
                let asked = {
                    let mut line = held(&shared.line);
                    let asked = line.open.remove(&id);
                    let is_open = |a: &Asked| matches!(a, Asked::Call(..) | Asked::Assist);
                    if !line.open.values().any(is_open) {
                        line.since = None;
                    }
                    asked
                };
                if matches!(asked, Some(Asked::Entities)) && message["success"] != true {
                    return Err(Trouble::Lost);
                }
                if let Some(asked) = asked {
                    answered(shared, asked, &message);
                }
            }
            Some("pong") => {
                held(&shared.line).open.remove(&id);
            }
            _ => {}
        }
    }
}

fn answered(shared: &Shared, asked: Asked, message: &Value) {
    let result = &message["result"];
    let good = message["success"] == true;
    let why = message["error"]["message"].as_str().map(str::to_owned);
    match asked {
        Asked::Lists if good => shared.change(|v| v.home.list(result)),
        Asked::Devices if good => shared.change(|v| v.home.place(result)),
        Asked::Areas if good => shared.change(|v| v.home.divide(result)),
        Asked::Call(call, set) => shared.change(|view| {
            if !good {
                view.unset(set);
                let name = view
                    .home
                    .get(&call.entity)
                    .map_or(&*call.entity, |e| e.name());
                let name = name.to_owned();
                view.said.push(Said::Refused { name, why });
            }
        }),
        Asked::Assist => shared.change(|view| {
            let response = &result["response"];
            let speech = response["speech"]["plain"]["speech"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned);
            let said = if !good {
                Said::NotDone(why)
            } else if response["response_type"] == "error" {
                Said::NotDone(speech.or(why))
            } else {
                Said::Assist(speech)
            };
            view.said.push(said);
        }),
        // Without a list all is there, only not in its place.
        Asked::Lists | Asked::Devices | Asked::Areas | Asked::Entities | Asked::Listen => {}
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::house::House;
    use crate::kept::Key;

    const LONG: Duration = Duration::from_secs(10);

    pub fn quick() -> Patience {
        Patience {
            look: Duration::from_millis(20),
            quiet: Duration::from_millis(300),
            asked: Duration::from_millis(100),
            pong: Duration::from_millis(200),
            set: Duration::from_secs(4),
            again: Duration::from_millis(30),
            most: Duration::from_millis(60),
        }
    }

    pub fn furnished() -> House {
        let house = House::new();
        let light = json!({"friendly_name": "客厅主灯"});
        house.set("light.main", "off", light);
        house.set("lock.door", "locked", json!({"friendly_name": "大门"}));
        house.state().entities = json!([{"ei": "light.main", "di": "d"}, {"ei": "lock.door"}]);
        house.state().devices = json!([{"id": "d", "area_id": "living"}]);
        house.state().areas = json!([{"area_id": "living", "name": "客厅"}]);
        house
    }

    /// Waits until the view is as it is to be.
    pub fn until(link: &Link, what: impl Fn(&View) -> bool) {
        let end = Instant::now() + LONG;
        while !what(&link.view()) {
            assert!(Instant::now() < end, "it did not come to that");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn link(house: &House) -> Link {
        Link::new(house.account(), quick(), || ())
    }

    fn light(view: &View) -> &str {
        view.home.get("light.main").map_or("", |e| &e.state)
    }

    #[test]
    fn an_ignored_attribute_can_still_release_a_slider() {
        let house = House::new();
        // The reader cannot process the next event until we accept each wake.
        let (wake, woken) = std::sync::mpsc::sync_channel(0);
        let patience = Patience {
            set: LONG * 2,
            ..Patience::default()
        };
        let link = Link::new(house.account(), patience, move || {
            let _ = wake.send(());
        });
        let next = || woken.recv_timeout(LONG).unwrap();
        for _ in 0..4 {
            next(); // Three lists and the first, empty snapshot.
        }
        assert!(link.view().known);
        house.set("light.main", "off", json!({}));
        next();

        let signal = |n: i32| json!({"c":{"light.main":{"+":{"a":{"signal_strength":n}}}}});
        house.tell(signal(-50));
        house.tell(json!({"c":{"light.main":{"+":{"s":"on"}}}}));
        until(&link, |v| light(v) == "on");
        next();

        link.view()
            .set
            .push(("light.main".into(), What::Brightness, 50, Instant::now()));
        house.tell(signal(-51));
        next();
        assert!(link.view().set.is_empty());
    }

    #[test]
    fn the_home_is_as_home_assistant_has_it() {
        let house = furnished();
        let link = link(&house);
        until(&link, |v| {
            v.home.in_area(Some("living")).len() == 1 && light(v) == "off"
        });
        assert_eq!(link.view().status, Status::Ready);
        house.set("light.main", "on", json!({"friendly_name": "客厅主灯"}));
        until(&link, |v| light(v) == "on");
        // A room gets another name.
        house.state().areas = json!([{"area_id": "living", "name": "起居室"}]);
        house.tell(json!({"event_type": "area_registry_updated"}));
        until(&link, |v| v.home.areas[0].name == "起居室");
        assert_eq!(light(&link.view()), "on");
    }

    #[test]
    fn what_the_person_wants_is_asked_and_a_refusal_told() {
        let house = furnished();
        let link = link(&house);
        until(&link, |v| v.known);
        let press = |link: &Link| {
            let call = link.view().home.get("light.main").unwrap().press().unwrap();
            link.call(call);
        };
        press(&link);
        until(&link, |v| v.busy.is_empty());
        let call = house.state().calls[0].clone();
        assert_eq!(
            (&call["domain"], &call["service"]),
            (&json!("light"), &json!("turn_on"))
        );
        assert_eq!(call["target"], json!({"entity_id": "light.main"}));
        assert_eq!(link.view().take_said(), []);
        house.state().refuses = Some("Not today".into());
        press(&link);
        until(&link, |v| !v.said.is_empty());
        let said = link.view().take_said();
        assert_eq!(said[0].says(), "客厅主灯：没有执行，Not today");
        // It is worded as it is shown, which may be after the language changed.
        lang::with(lang::Lang::En, || {
            assert_eq!(said[0].says(), "Couldn’t control 客厅主灯: Not today");
        });
        link.say("打开客厅灯");
        until(&link, |v| !v.said.is_empty());
        let answer = Said::Assist(Some("已打开客厅灯".into()));
        assert_eq!(link.view().take_said(), [answer]);
        assert_eq!(house.state().calls[2]["text"], "打开客厅灯");
        let error = json!({"success":true,"result":{"response":{"response_type":"error"}}});
        answered(&link.shared, Asked::Assist, &error);
        let said = link.view().take_said();
        assert_eq!(said, [Said::NotDone(None)]);
        assert_eq!(said[0].says(), "Assist 没有执行，没有说明原因");
        assert_eq!(Said::Assist(None).says(), "Assist：好了");
        for said in [Said::NotDone(None), Said::Assist(None)] {
            lang::with(lang::Lang::En, || {
                assert!(!lang::has_chinese(&said.says()), "{said:?}");
            });
        }
    }

    #[test]
    fn a_lost_connection_comes_back_and_what_went_meanwhile_is_gone() {
        let house = furnished();
        let link = link(&house);
        until(&link, |v| v.known);
        house.state().states.remove("lock.door");
        house.hang_up();
        until(&link, |v| {
            v.home.get("lock.door").is_none() && v.status == Status::Ready
        });
        assert_eq!(light(&link.view()), "off");
        assert_eq!(house.state().connections, 2);
        // It is told that nobody knows whether it was done, and the house is still to be seen.
        house.state().mute = true;
        let call = link.view().home.get("light.main").unwrap().press().unwrap();
        link.call(call);
        until(&link, |v| v.busy == ["light.main"]);
        house.hang_up();
        until(&link, |v| !v.said.is_empty() && v.busy.is_empty());
        assert!(link.view().known);
    }

    #[test]
    fn an_order_takes_as_long_as_it_takes_while_home_assistant_is_there() {
        let house = furnished();
        house.state().mute = true;
        let link = link(&house);
        until(&link, |v| v.known);
        let call = link.view().home.get("light.main").unwrap().press().unwrap();
        link.call(call);
        std::thread::sleep(Duration::from_millis(900));
        assert_eq!((link.view().busy.len(), house.state().connections), (1, 1));
        // One that says nothing more at all is gone.
        house.state().deaf = true;
        until(&link, |_| house.state().connections == 2);
    }

    #[test]
    fn a_sign_of_life_is_no_message_to_wait_for_more_of() {
        let house = furnished();
        let link = link(&house);
        until(&link, |v| v.known);
        // Nothing comes after it, and it is found out as soon as without it.
        house.state().deaf = true;
        house.ping();
        let start = Instant::now();
        until(&link, |_| house.state().connections == 2);
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_house_that_does_not_tell_its_states_is_asked_again() {
        let house = furnished();
        house.state().secretive = true;
        let link = link(&house);
        until(&link, |v| v.status == Status::Not(Trouble::Lost));
        house.state().secretive = false;
        until(&link, |v| v.status == Status::Ready);
    }

    #[test]
    fn a_slider_goes_back_when_it_was_not_set() {
        let house = furnished();
        let can = json!({"brightness": 255, "supported_color_modes": ["brightness"]});
        house.set("light.main", "on", can);
        let set = Duration::from_millis(300);
        let link = Link::new(house.account(), Patience { set, ..quick() }, || ());
        let value = |v: &View| v.dials(v.home.get("light.main").unwrap())[0].value;
        until(&link, |v| v.known);
        house.state().refuses = Some("Not today".into());
        link.dial("light.main", What::Brightness, 30);
        until(&link, |v| !v.said.is_empty());
        assert_eq!(value(&link.view()), 100, "it was refused");
        // It is done, and the light never says so.
        link.dial("light.main", What::Brightness, 40);
        assert_eq!(value(&link.view()), 40);
        until(&link, |v| value(v) == 100);
        // The first of two is refused, which says nothing of the second.
        house.state().refuses = Some("Not today".into());
        link.view().take_said();
        link.dial("light.main", What::Brightness, 50);
        link.dial("light.main", What::Brightness, 60);
        until(&link, |v| !v.said.is_empty());
        assert_eq!(value(&link.view()), 60);
    }

    #[test]
    fn who_is_signed_out_is_not_asked_for_again_and_again() {
        let house = furnished();
        house.state().signed_out = true;
        let mut account = house.account();
        for key in [account.key.clone(), Key::Made("old".into())] {
            account.key = key;
            let link = Link::new(account.clone(), quick(), || ());
            until(&link, |v| v.status == Status::Not(Trouble::SignedOut));
        }
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(house.state().connections, 1);
    }

    #[test]
    fn drop_returns_promptly_and_the_worker_releases_the_connection() {
        let house = furnished();
        let link = link(&house);
        until(&link, |v| v.known);
        let shared = Arc::downgrade(&link.shared);
        let start = Instant::now();
        drop(link);
        assert!(start.elapsed() < Duration::from_millis(200));
        while shared.strong_count() != 0 {
            assert!(start.elapsed() < LONG, "worker still holds the connection");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
