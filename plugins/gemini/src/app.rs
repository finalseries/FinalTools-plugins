//! A question sent through the Gemini app: a new chat, the question written in its box, and its send button pressed. The
//! app has no way in for this, so it is done as a screen reader would, through UI Automation (`win.rs`). What is here is
//! the order of things and when to stop, on a [`Gemini`] that a test can stand in for.
//!
//! Nothing is pressed on a guess. When the page is not as it is known to be, it is left as it is and the person is told.

use std::time::Duration;

/// How long the app has to start and show its page.
const START: Duration = Duration::from_secs(30);
/// How long a new chat has to open, and its page to come to rest.
const OPEN: Duration = Duration::from_secs(2);
/// How often the link to one is pressed: a window that was just shown may pass over the first.
const PRESSES: u32 = 5;
const REST: Duration = Duration::from_secs(10);
/// How long a model that was chosen has to be the one the page names.
const CHOOSE: Duration = Duration::from_secs(4);
/// How long the page has to take the question in and show its send button.
const TAKE: Duration = Duration::from_secs(5);
/// How long the question has to leave the box once it is sent.
const LEAVE: Duration = Duration::from_secs(8);

/// Where a page of the app is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// A chat with nothing in it yet.
    New,
    Chat,
    /// The settings, a list of chats and the like.
    Other,
}

/// Where `url` is, or none when it is not a page of the main window: the small window's has `/mini`.
pub fn place(url: &str) -> Option<Place> {
    let rest = url.strip_prefix("https://gemini.google.com")?;
    let path = rest.split(['?', '#']).next().unwrap_or_default();
    if !path.is_empty() && !path.starts_with('/') {
        return None;
    }
    let mut parts = path.split('/').filter(|p| !p.is_empty()).peekable();
    // `/u/1` is the second account signed in.
    if parts.next_if_eq(&"u").is_some() {
        parts.next();
    }
    match (parts.next(), parts.next()) {
        (None | Some("app"), None) => Some(Place::New),
        (Some("app"), Some(_)) => Some(Place::Chat),
        (Some("mini"), _) => None,
        _ => Some(Place::Other),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Button {
    /// UI Automation's name for it, the same as long as it is there.
    pub id: Vec<i32>,
    pub name: String,
    pub enabled: bool,
}

/// The page as it is at one moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
    pub place: Place,
    /// What is written in the box: empty when nothing is, none when there is no box.
    pub draft: Option<String>,
    /// Whether there is a link to a new chat.
    pub start: bool,
    /// What the button says that opens the list of models: which one is on, in the page's language. The models' own names are
    /// the same in all.
    pub mode: Option<String>,
    pub buttons: Vec<Button>,
}

pub trait Gemini {
    /// Brings the app's window to the front, starting the app if it has none. Whether there is an app at all.
    fn surface(&mut self) -> bool;
    /// None while there is no page to see.
    fn look(&mut self) -> Option<Look>;
    /// Presses the link to a new chat that the last look found.
    fn start(&mut self);
    /// Opens the list of models that the last look found the button of, and chooses the one whose name has `model` in it. The
    /// list is closed when this returns. Takes a second or two.
    fn choose(&mut self, model: &str);
    /// Writes in the box that the last look found.
    fn write(&mut self, text: &str);
    /// Presses a button of the last look. False only when the app was asked nothing: a press it did not answer may have
    /// counted.
    fn press(&mut self, button: &Button) -> bool;
    /// Waits a moment. The time since the first.
    fn pause(&mut self) -> Duration;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Opening,
    Starting,
    Choosing,
    Writing,
    Sent,
}

/// Why the question was not sent, or is not known to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Stopped,
    NotInstalled,
    /// No page with a box or a link to a new chat came.
    NoPage,
    /// Something the person wrote is in the box.
    Draft,
    NoNewChat,
    /// The model that is wanted is not the one that would answer.
    NoModel,
    NotWritten,
    /// The question is in the box, but no button is known to send it.
    NoButton,
    /// The button was pressed, and the question is still in the box.
    Unsure,
}

/// The send button's whole name, as the page may have it in each language. Nothing else tells it apart: its class is that
/// of most others, and one that merely speaks of sending, such as "Send feedback", is not it.
// One language: the names that the page of Gemini gives its button.
const SEND: &[&str] = &[
    "Send message",
    "Send",
    "发送",
    "发送消息",
    "傳送訊息",
    "傳送",
    "メッセージを送信",
    "プロンプトを送信",
    "送信",
    "메시지 보내기",
    "보내기",
    "Nachricht senden",
    "Senden",
    "Envoyer le message",
    "Envoyer un message",
    "Envoyer",
    "Enviar mensaje",
    "Enviar mensagem",
    "Enviar",
    "Invia messaggio",
    "Invia",
    "Bericht verzenden",
    "Verzenden",
    "Отправить сообщение",
    "Отправить",
    "Надіслати повідомлення",
    "Надіслати",
    "Wyślij wiadomość",
    "Wyślij",
    "Mesaj gönder",
    "Gönder",
    "Kirim pesan",
    "Kirim",
    "Gửi tin nhắn",
    "Gửi",
    "ส่งข้อความ",
    "ส่ง",
    "मैसेज भेजें",
    "भेजें",
    "إرسال رسالة",
    "إرسال",
    "שליחת הודעה",
    "שליחה",
    "Skicka meddelande",
    "Skicka",
];

/// The button that is there now that something is written, and says that it sends. Others come as well, such as the one
/// that makes the box larger; a page in a language that is not known here has none.
fn send_button<'a>(before: &[Button], now: &'a [Button]) -> Option<&'a Button> {
    let sends = |b: &&Button| {
        b.enabled && SEND.contains(&b.name.trim()) && !before.iter().any(|a| a.id == b.id)
    };
    let mut found = now.iter().filter(sends);
    match (found.next(), found.next()) {
        (one, None) => one,
        _ => None,
    }
}

/// The plan, as the button of the account says it: `Google Account: Name (address) Pro`, in the page's language. Empty for
/// none, and nothing when it says something else.
pub fn plan(button: &str) -> Option<String> {
    // One language: the page's own bracket.
    let (_, plan) = button.rsplit_once([')', '）'])?;
    Some(plan.trim().into())
}

/// The page may write a space and the end of a line in its own way, but has as many of them.
fn same(a: &str, b: &str) -> bool {
    let plain = |s: &str| s.replace("\r\n", "\n").replace('\u{a0}', " ");
    plain(a) == plain(b)
}

/// Looks until `enough`: the look that was, or none after `limit`. A look takes a while, so `going` is asked after it
/// as well: nothing is done on one that is not wanted any more.
fn until(
    g: &mut impl Gemini,
    limit: Duration,
    going: &mut dyn FnMut() -> bool,
    mut enough: impl FnMut(&Look) -> bool,
) -> Result<Option<Look>, Why> {
    let began = g.pause();
    loop {
        if !going() {
            return Err(Why::Stopped);
        }
        let look = g.look().filter(|l| enough(l));
        if !going() {
            return Err(Why::Stopped);
        }
        if look.is_some() {
            return Ok(look);
        }
        if g.pause() - began > limit {
            return Ok(None);
        }
    }
}

/// Sends `question` to a new chat, for the model with `model` in its name, or the one that is on when that is empty. `step` hears where it is, and says whether to go on; once the button is pressed it is
/// not asked any more.
pub fn send(
    g: &mut impl Gemini,
    question: &str,
    model: &str,
    mut step: impl FnMut(Step) -> bool,
) -> Result<(), Why> {
    if !g.surface() {
        return Err(Why::NotInstalled);
    }
    let ready = |l: &Look| l.draft.is_some() || l.start;
    let page = until(g, START, &mut || step(Step::Opening), ready)?.ok_or(Why::NoPage)?;
    // It may just have started, behind other windows.
    g.surface();
    if page.draft.as_ref().is_some_and(|d| !d.is_empty()) {
        return Err(Why::Draft);
    }
    let empty = |l: &Look| l.place == Place::New && l.draft.as_deref() == Some("");
    let mut opened = empty(&page);
    for _ in 0..PRESSES {
        if opened {
            break;
        }
        g.start();
        let mut typed = false;
        let new = |l: &Look| {
            // The person may have begun to write while this went on.
            typed = l.draft.as_ref().is_some_and(|d| !d.is_empty());
            typed || empty(l)
        };
        opened = until(g, OPEN, &mut || step(Step::Starting), new)?.is_some();
        if typed {
            return Err(Why::Draft);
        }
    }
    if !opened {
        return Err(Why::NoNewChat);
    }
    let is = |l: &Look| {
        let on = l.mode.as_ref().is_some_and(|m| m.contains(model));
        model.is_empty() || on
    };
    if !model.is_empty() {
        let named = |l: &Look| l.mode.is_some();
        let page = until(g, CHOOSE, &mut || step(Step::Choosing), named)?.ok_or(Why::NoModel)?;
        if !is(&page) {
            g.choose(model);
            until(g, CHOOSE, &mut || step(Step::Choosing), is)?.ok_or(Why::NoModel)?;
        }
    }
    // A page that has just opened still gets buttons of its own.
    let mut last: Option<Vec<Button>> = None;
    // The person may choose another model at any time.
    let mut right = true;
    let settled = |l: &Look| {
        let same = empty(l) && last.as_ref() == Some(&l.buttons);
        last = Some(l.buttons.clone());
        right = is(l);
        same && right
    };
    let before = until(g, REST, &mut || step(Step::Writing), settled)?;
    let not = if right { Why::NoNewChat } else { Why::NoModel };
    let before = before.ok_or(not)?;
    g.write(question);
    let mut written = false;
    let taken = until(g, TAKE, &mut || step(Step::Writing), |l| {
        written = l.place == Place::New && l.draft.as_ref().is_some_and(|d| same(d, question));
        right = is(l);
        written && right && send_button(&before.buttons, &l.buttons).is_some()
    })?;
    let Some(taken) = taken else {
        return Err(match (written, right) {
            (false, _) => Why::NotWritten,
            (_, false) => Why::NoModel,
            _ => Why::NoButton,
        });
    };
    let button = send_button(&before.buttons, &taken.buttons).ok_or(Why::NoButton)?;
    if !step(Step::Writing) {
        return Err(Why::Stopped);
    }
    if !g.press(button) {
        return Err(Why::NoButton);
    }
    step(Step::Sent);
    let left = |l: &Look| l.draft.as_deref() == Some("");
    let gone = until(g, LEAVE, &mut || true, left)?;
    gone.map(|_| ()).ok_or(Why::Unsure)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::*;

    const QUESTION: &str = "天空 为什么是蓝的";

    /// An app that does what is asked of it, but for what a test says.
    struct App {
        installed: bool,
        /// Looks before there is a page.
        loading: u32,
        page: Look,
        /// The press on the link that opens a new chat, from 1; 0 for none.
        starts: u32,
        /// What the person writes when the link is pressed.
        types: &'static str,
        takes: bool,
        switch_chat: bool,
        /// What is new once something is written.
        shows: Vec<Button>,
        sends: bool,
        /// Whether it can be asked to press at all.
        presses: bool,
        /// The models it lets be chosen.
        models: &'static [&'static str],
        chosen: u32,
        /// The look before which the person has another model on, from 1; 0 for none.
        drifts: (u32, Option<&'static str>),
        looks: Rc<Cell<u32>>,
        /// How many looks there had been at each thing that was done to the page.
        did: Vec<u32>,
        pressed: Vec<String>,
        started: u32,
        time: Duration,
    }

    fn button(id: i32, name: &str) -> Button {
        Button {
            id: vec![42, id],
            name: name.into(),
            enabled: true,
        }
    }

    fn app(place: Place, draft: &str) -> App {
        App {
            installed: true,
            loading: 3,
            page: Look {
                place,
                draft: Some(draft.into()),
                start: true,
                mode: Some("Open mode picker, currently \"Helium\"".into()),
                buttons: vec![button(1, "Tools"), button(2, "Microphone")],
            },
            starts: 1,
            types: "",
            takes: true,
            switch_chat: false,
            shows: vec![button(3, "Bericht verzenden")],
            sends: true,
            presses: true,
            models: &["Helium", "Neon"],
            chosen: 0,
            drifts: (0, None),
            looks: Rc::default(),
            did: vec![],
            pressed: vec![],
            started: 0,
            time: Duration::ZERO,
        }
    }

    impl Gemini for App {
        fn surface(&mut self) -> bool {
            self.installed
        }

        fn look(&mut self) -> Option<Look> {
            self.looks.set(self.looks.get() + 1);
            if self.drifts.0 == self.looks.get() {
                self.page.mode = self.drifts.1.map(Into::into);
            }
            if self.loading > 0 {
                self.loading -= 1;
                return None;
            }
            Some(self.page.clone())
        }

        fn start(&mut self) {
            self.did.push(self.looks.get());
            self.started += 1;
            if self.starts == self.started {
                self.page.place = Place::New;
                self.page.draft = Some(String::new());
            } else if !self.types.is_empty() {
                self.page.draft = Some(self.types.into());
            }
        }

        fn choose(&mut self, model: &str) {
            self.chosen += 1;
            if self.models.contains(&model) {
                self.page.mode = Some(format!("目前為「{model} 高」模式"));
            }
        }

        fn write(&mut self, text: &str) {
            self.did.push(self.looks.get());
            if self.takes {
                if self.switch_chat {
                    self.page.place = Place::Chat;
                }
                self.page.draft = Some(text.replace(' ', "\u{a0}"));
                self.page.buttons.append(&mut self.shows);
            }
        }

        fn press(&mut self, button: &Button) -> bool {
            if !self.presses {
                return false;
            }
            self.did.push(self.looks.get());
            self.pressed.push(button.name.clone());
            if self.sends {
                self.page.place = Place::Chat;
                self.page.draft = Some(String::new());
            }
            true
        }

        fn pause(&mut self) -> Duration {
            self.time += Duration::from_millis(100);
            self.time
        }
    }

    fn ask(app: &mut App) -> Result<(), Why> {
        send(app, QUESTION, "", |_| true)
    }

    #[test]
    fn never_send_a_matching_draft_in_a_different_chat() {
        let mut app = app(Place::New, "");
        app.switch_chat = true;
        assert_eq!(ask(&mut app), Err(Why::NotWritten));
        assert!(app.pressed.is_empty());
    }

    #[test]
    fn the_model_that_is_wanted_answers_or_nothing_is_sent() {
        let ask = |app: &mut App, model| send(app, QUESTION, model, |_| true);
        for (model, chosen, done) in [
            ("", 0, Ok(())),
            ("Helium", 0, Ok(())),
            ("Neon", 1, Ok(())),
            ("Carbon", 1, Err(Why::NoModel)),
        ] {
            let mut app = app(Place::Chat, "");
            assert_eq!(ask(&mut app, model), done);
            assert_eq!(app.chosen, chosen);
            assert_eq!(app.pressed.is_empty(), done.is_err());
        }
        let mut app = app(Place::Chat, "");
        app.page.mode = None;
        assert_eq!(ask(&mut app, "Neon"), Err(Why::NoModel));
        assert!(app.pressed.is_empty() && app.chosen == 0);
    }

    #[test]
    fn a_model_that_is_changed_on_the_way_is_not_asked() {
        let ask = |drifts| {
            let mut app = app(Place::Chat, "");
            app.drifts = drifts;
            (send(&mut app, QUESTION, "Neon", |_| true), app)
        };
        let press = ask((0, None)).1.did[2];
        for mode in [None, Some("Helium")] {
            for look in 1..=press {
                let (done, app) = ask((look, mode));
                let neon = app.page.mode.is_some_and(|m| m.contains("Neon"));
                assert_eq!(app.pressed.len(), usize::from(neon), "{look}");
                let expected = if neon { Ok(()) } else { Err(Why::NoModel) };
                assert_eq!(done, expected, "{look}");
            }
        }
    }

    #[test]
    fn the_button_of_the_account_says_the_plan() {
        let is = |plan: &str| Some(plan.to_string());
        let named = |end: &str| plan(&format!("Google 帳戶：A (B) C (a@example.com){end}"));
        assert_eq!((named(" Pro"), named(" ")), (is("Pro"), is("")));
        assert_eq!(plan("Sign in"), None);
    }

    #[test]
    fn a_question_goes_to_a_new_chat() {
        let mut app = app(Place::Chat, "");
        assert_eq!(ask(&mut app), Ok(()));
        assert_eq!(
            (app.started, app.pressed),
            (1, vec!["Bericht verzenden".into()])
        );
    }

    #[test]
    fn an_empty_chat_is_used_as_it_is() {
        let mut app = app(Place::New, "");
        assert_eq!(ask(&mut app), Ok(()));
        assert_eq!((app.started, app.pressed.len()), (0, 1));
    }

    #[test]
    fn a_page_without_a_box_has_a_link_to_a_new_chat() {
        let mut app = app(Place::Other, "");
        app.page.draft = None;
        assert_eq!(ask(&mut app), Ok(()));
        assert_eq!(app.started, 1);
    }

    #[test]
    fn what_the_person_wrote_is_left_there() {
        for place in [Place::New, Place::Chat] {
            let mut app = app(place, "half a sentence");
            assert_eq!(ask(&mut app), Err(Why::Draft));
            assert_eq!(app.page.draft.as_deref(), Some("half a sentence"));
            assert_eq!((app.started, app.pressed.len()), (0, 0));
        }
    }

    #[test]
    fn a_link_that_did_nothing_is_pressed_again() {
        let mut late = app(Place::Chat, "");
        late.starts = 3;
        assert_eq!(ask(&mut late), Ok(()));
        assert_eq!((late.started, late.pressed.len()), (3, 1));

        let mut writing = app(Place::Chat, "");
        (writing.starts, writing.types) = (3, "half");
        assert_eq!(ask(&mut writing), Err(Why::Draft));
        assert_eq!((writing.started, writing.pressed.len()), (1, 0));
    }

    #[test]
    fn nothing_is_pressed_on_a_page_that_is_not_as_it_should_be() {
        let mut none = app(Place::New, "");
        none.installed = false;
        assert_eq!(ask(&mut none), Err(Why::NotInstalled));

        let mut silent = app(Place::New, "");
        silent.loading = u32::MAX;
        assert_eq!(ask(&mut silent), Err(Why::NoPage));

        let mut stuck = app(Place::Chat, "");
        stuck.starts = 0;
        assert_eq!(ask(&mut stuck), Err(Why::NoNewChat));

        let mut deaf = app(Place::New, "");
        deaf.takes = false;
        assert_eq!(ask(&mut deaf), Err(Why::NotWritten));

        let mut bare = app(Place::New, "");
        bare.shows = vec![];
        assert_eq!(ask(&mut bare), Err(Why::NoButton));

        let mut other = app(Place::New, "");
        other.shows = vec![button(3, "使用全螢幕輸入模式"), button(4, "Send feedback")];
        assert_eq!(ask(&mut other), Err(Why::NoButton));

        let mut two = app(Place::New, "");
        two.shows = vec![button(3, "Send"), button(4, "Send message")];
        assert_eq!(ask(&mut two), Err(Why::NoButton));

        let mut gone = app(Place::New, "");
        gone.presses = false;
        assert_eq!(ask(&mut gone), Err(Why::NoButton));

        for app in [none, silent, stuck, deaf, bare, other, two, gone] {
            assert!(app.pressed.is_empty());
        }
    }

    #[test]
    fn the_send_button_is_known_by_its_whole_name() {
        for (other, name) in [
            ("提示", "傳送訊息"),
            ("Expand", "傳送訊息"),
            ("Expand", "发送"),
            ("Expand", "Send message"),
            ("Expand", "Wyślij"),
            ("Expand", "Gönder"),
            ("Expand", "Skicka"),
        ] {
            let mut known = app(Place::New, "");
            known.shows = vec![button(3, other), button(4, name)];
            assert_eq!(ask(&mut known), Ok(()), "{name}");
            assert_eq!(known.pressed, [name]);
        }
        for name in ["Send feedback", "不发送", ""] {
            let mut other = app(Place::New, "");
            other.shows = vec![button(3, name)];
            assert_eq!(ask(&mut other), Err(Why::NoButton), "{name}");
        }
    }

    #[test]
    fn what_is_in_the_box_has_every_space_of_the_question() {
        assert!(same("a\u{a0} b\r\n  c", "a  b\n  c"));
        for other in ["ab\n  c", "a b\n  c", "a  b   c", "a  b\nc"] {
            assert!(!same(other, "a  b\n  c"), "{other:?}");
        }
    }

    /// The person stops it while the page is looked at, whichever look that is.
    #[test]
    fn nothing_is_done_after_it_was_stopped() {
        let mut whole = app(Place::Chat, "");
        assert_eq!(ask(&mut whole), Ok(()));
        assert_eq!(whole.did.len(), 3, "the link, the box and the button");
        for stop in 1..=whole.did[2] {
            let mut app = app(Place::Chat, "");
            let looks = app.looks.clone();
            let done = send(&mut app, QUESTION, "", |_| looks.get() < stop);
            assert_eq!(done, Err(Why::Stopped), "in look {stop}");
            assert!(app.did.iter().all(|at| *at < stop), "{:?}", app.did);
        }

        // And between the last look and the press.
        let mut asked = 0;
        let all = |_| {
            asked += 1;
            true
        };
        assert_eq!(send(&mut app(Place::Chat, ""), QUESTION, "", all), Ok(()));
        let (mut app, mut n) = (app(Place::Chat, ""), 0);
        // The last two are the one before the press and `Sent`.
        let done = send(&mut app, QUESTION, "", |_| {
            n += 1;
            n < asked - 1
        });
        assert_eq!((done, app.pressed.len()), (Err(Why::Stopped), 0));
    }

    #[test]
    fn a_question_that_stays_in_the_box_is_not_pressed_again() {
        let mut app = app(Place::New, "");
        app.sends = false;
        assert_eq!(ask(&mut app), Err(Why::Unsure));
        assert_eq!(app.pressed.len(), 1);
    }

    #[test]
    fn it_stops_when_told_to_until_the_button_is_pressed() {
        for at in [Step::Opening, Step::Starting, Step::Writing] {
            let mut app = app(Place::Chat, "");
            assert_eq!(send(&mut app, QUESTION, "", |s| s != at), Err(Why::Stopped));
            assert!(app.pressed.is_empty());
        }
        let mut app = app(Place::Chat, "");
        assert_eq!(send(&mut app, QUESTION, "", |s| s != Step::Sent), Ok(()));
    }

    #[test]
    fn an_address_says_where_the_page_is() {
        let at = |path: &str| place(&format!("https://gemini.google.com{path}"));
        for path in ["", "/", "/app", "/app/", "/app?hl=en", "/u/1/app", "/u/1"] {
            assert_eq!(at(path), Some(Place::New), "{path}");
        }
        for path in ["/app/0123abcd", "/u/2/app/0123abcd?x=1"] {
            assert_eq!(at(path), Some(Place::Chat), "{path}");
        }
        assert_eq!(at("/gems/view"), Some(Place::Other));
        assert_eq!(at("/mini"), None);
        assert_eq!(at("/u/1/mini/0123"), None);
        assert_eq!(place("https://gemini.google.com.evil.com/app"), None);
        assert_eq!(place("https://accounts.google.com/"), None);
    }
}
