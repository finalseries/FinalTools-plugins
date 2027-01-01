//! The plug-in as FinalTools would run it, against a stand-in for yohaneowo.com and the place its files go, on this computer:
//! what it is told, what it answers, and what arrives.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ft_plugin_guest::core::protocol::{
    AccountState, FileId, FromPlugin, PassOutcome, RequestId, ToPlugin,
};
use ft_plugin_guest::core::ui::{DroppedFile, Event, Kind, ListRow, Tree};
use ft_plugin_guest::{deliver, sent, Host, Plugin};
use serde_json::{json, Value};

use crate::desktop::Desktop;
use crate::files::{self, Item};
use crate::hub::{Said, State};
use crate::job::{Job, Kept, Why};
use crate::kept;
use crate::panel::{self, Fixed};
use crate::site::{Limits, Listed, New, No, Sent, Site, AT_ONCE};
use crate::SendLink;

const PART: usize = 64 << 10;
/// More than any of this takes.
const LONG: Duration = Duration::from_secs(30);

// The stand-in.

#[derive(Default)]
struct Stored {
    title: String,
    days: u64,
    asked: Value,
    files: Vec<(String, usize)>,
    parts: HashMap<(usize, usize), Vec<u8>>,
    done: HashSet<usize>,
    ready: bool,
}

impl Stored {
    fn missing(&self, n: usize) -> Vec<usize> {
        let count = self.files[n].1.div_ceil(PART);
        (0..count)
            .filter(|p| !self.parts.contains_key(&(n, *p)))
            .collect()
    }

    fn whole(&self, n: usize) -> Vec<u8> {
        let count = self.files[n].1.div_ceil(PART);
        (0..count)
            .flat_map(|p| self.parts[&(n, p)].clone())
            .collect()
    }
}

#[derive(Default)]
struct Books {
    sends: Vec<(String, Stored)>,
    /// No two have the same name: parts of one that is gone may still be on their way.
    made: usize,
    asked: Vec<String>,
    /// Passes that are good.
    passes: HashSet<String>,
    /// Instead of the next answers: a status and a body, for requests that begin with this.
    odd: Vec<(&'static str, u16, &'static str)>,
    /// Connections that carry a part are cut after so many of its bytes, so often.
    cuts: (usize, usize),
    /// Every connection is closed without a word.
    down: bool,
    /// Parts wait so long before they are taken.
    slow: Duration,
    /// The list takes so long.
    late: Duration,
    used: u64,
    removed: Vec<&'static str>,
}

struct Fake {
    books: Arc<Mutex<Books>>,
    port: u16,
    over: Arc<AtomicBool>,
    door: Option<JoinHandle<()>>,
}

impl Fake {
    fn new() -> Fake {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let books = Arc::<Mutex<Books>>::default();
        let over = Arc::<AtomicBool>::default();
        let (theirs, ends) = (books.clone(), over.clone());
        let door = std::thread::spawn(move || {
            let mut visits = Vec::new();
            for stream in listener.incoming().flatten() {
                if ends.load(Ordering::SeqCst) {
                    break;
                }
                let (books, line) = (theirs.clone(), stream.try_clone().unwrap());
                let visit = move || {
                    while serve(&stream, &books, port).is_some() {}
                    // The other one is still held for the end.
                    let _ = stream.shutdown(Shutdown::Both);
                };
                visits.push((line, std::thread::spawn(visit)));
            }
            for (line, visit) in visits {
                let _ = line.shutdown(Shutdown::Both);
                visit.join().unwrap();
            }
        });
        Fake {
            books,
            port,
            over,
            door: Some(door),
        }
    }

    fn books(&self) -> MutexGuard<'_, Books> {
        self.books.lock().unwrap()
    }

    fn site(&self) -> Site {
        Site::at(format!("http://127.0.0.1:{}", self.port))
    }

    fn link(&self, id: &str) -> String {
        format!("http://127.0.0.1:{}/s/{id}", self.port)
    }

    fn puts(&self) -> usize {
        let books = self.books();
        books.asked.iter().filter(|a| a.starts_with("PUT")).count()
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.over.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        let door = self.door.take().map(JoinHandle::join);
        // Not a second panic in a test that failed.
        assert!(std::thread::panicking() || door.is_some_and(|d| d.is_ok()));
    }
}

/// One request; none when the connection is over.
fn serve(stream: &TcpStream, books: &Mutex<Books>, port: u16) -> Option<()> {
    let mut reader = BufReader::new(stream);
    let mut first = String::new();
    if reader.read_line(&mut first).ok()? == 0 || books.lock().unwrap().down {
        return None;
    }
    let (mut length, mut pass) = (0, String::new());
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let Some((name, value)) = line.trim().split_once(": ") else {
            break;
        };
        match name.to_ascii_lowercase().as_str() {
            "content-length" => length = value.parse().ok()?,
            "authorization" => pass = value.strip_prefix("Bearer ")?.into(),
            _ => {}
        }
    }
    let request = first.rsplit_once(' ')?.0.to_string();
    let put = request.starts_with("PUT");
    if put {
        let mut b = books.lock().unwrap();
        if b.cuts.0 > 0 {
            b.cuts.0 -= 1;
            let bytes = b.cuts.1;
            drop(b);
            std::io::copy(
                &mut reader.by_ref().take(bytes as u64),
                &mut std::io::sink(),
            )
            .ok()?;
            return None;
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    let (slow, late) = {
        let books = books.lock().unwrap();
        (books.slow, books.late)
    };
    match put {
        true => std::thread::sleep(slow),
        false if request.starts_with("GET") => std::thread::sleep(late),
        false => {}
    }
    let (status, answer) = answer(&mut books.lock().unwrap(), &request, &pass, body, port);
    let head = format!(
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\n\r\n",
        answer.len()
    );
    let mut stream = stream;
    stream
        .write_all(&[head.as_bytes(), answer.as_bytes()].concat())
        .ok()
}

fn answer(b: &mut Books, request: &str, pass: &str, body: Vec<u8>, port: u16) -> (u16, String) {
    b.asked.push(request.into());
    if let Some(at) = b.odd.iter().position(|(of, ..)| request.starts_with(of)) {
        let (_, status, body) = b.odd.remove(at);
        return (status, body.into());
    }
    let (verb, path) = request.split_once(' ').unwrap();
    if let Some(place) = path.strip_prefix("/gate/") {
        assert!(pass.is_empty(), "the pass is for the site alone");
        let mut at = place.split('/');
        let mut next = || at.next().unwrap().to_string();
        let (id, n, part): (_, usize, usize) =
            (next(), next().parse().unwrap(), next().parse().unwrap());
        let send = b.sends.iter_mut().find(|s| s.0 == id);
        let Some((_, send)) = send else {
            return (404, "{}".into());
        };
        let want = PART.min(send.files[n].1 - part * PART);
        assert_eq!(body.len(), want);
        send.parts.insert((n, part), body);
        return (200, "{}".into());
    }
    let error = |status, error: &str| (status, json!({ "error": error }).to_string());
    if !b.passes.contains(pass) {
        return error(401, "unauthorized");
    }
    let body: Value = serde_json::from_slice(&body).unwrap_or_default();
    let rest = path.strip_prefix("/api/send").unwrap();
    let (id, parts) = match rest.trim_start_matches('/').split_once('/') {
        Some((id, _)) => (id, true),
        None => (rest.trim_start_matches('/'), false),
    };
    if id.is_empty() && verb == "POST" {
        let files = body["files"].as_array().unwrap().iter();
        let file = |f: &Value| {
            let name = f["name"].as_str().unwrap().to_string();
            (name, f["bytes"].as_u64().unwrap() as usize)
        };
        let id = format!("send{}", b.made);
        b.made += 1;
        let send = Stored {
            title: body["title"].as_str().unwrap().into(),
            days: body["days"].as_u64().unwrap(),
            files: files.map(file).collect(),
            asked: body,
            ..Stored::default()
        };
        b.sends.push((id.clone(), send));
        let removed = std::mem::take(&mut b.removed);
        let made =
            json!({ "id": id, "path": format!("/s/{id}"), "partBytes": PART, "removed": removed });
        return (200, made.to_string());
    }
    if id.is_empty() {
        let one = |(id, s): &(String, Stored)| {
            json!({
                "id": id, "title": s.title, "state": if s.ready { "ready" } else { "uploading" },
                "bytes": s.files.iter().map(|f| f.1).sum::<usize>(), "files": s.files.len(),
                "createdAt": "2026-12-29T00:00:00.000Z", "expiresAt": "2099-01-01T00:00:00.000Z",
                "downloads": 0, "maxDownloads": s.asked["maxDownloads"], "password": false,
            })
        };
        let sends: Vec<Value> = b.sends.iter().rev().map(one).collect();
        let limits = json!({ "bytes": 2_000_000_000u64, "days": 3, "maxDays": 7, "files": 500 });
        return (
            200,
            json!({ "sends": sends, "used": b.used, "limits": limits }).to_string(),
        );
    }
    let Some(at) = b.sends.iter().position(|s| s.0 == id) else {
        return error(410, "gone");
    };
    if verb == "DELETE" {
        b.sends.remove(at);
        return (200, "{}".into());
    }
    let send = &mut b.sends[at].1;
    if verb == "PATCH" {
        send.days = body["days"].as_u64().unwrap();
        return (
            200,
            json!({ "expiresAt": "2099-01-01T00:00:00.000Z" }).to_string(),
        );
    }
    assert!(parts);
    let n = body["file"].as_u64().unwrap() as usize;
    let missing = send.missing(n);
    if missing.is_empty() {
        send.done.insert(n);
        let empty = send.files.iter().filter(|f| f.1 == 0).count();
        send.ready = send.done.len() + empty == send.files.len();
        return (
            200,
            json!({ "done": true, "ready": send.ready, "parts": [] }).to_string(),
        );
    }
    let part = |p: &usize| {
        json!({
            "part": p + 1, "from": p * PART, "bytes": PART.min(send.files[n].1 - p * PART),
            "url": format!("http://127.0.0.1:{port}/gate/{id}/{n}/{p}"),
        })
    };
    let parts: Vec<Value> = missing.iter().take(AT_ONCE).map(part).collect();
    (
        200,
        json!({ "done": false, "ready": false, "parts": parts }).to_string(),
    )
}

// The person's computer.

#[derive(Default)]
struct Desk {
    copied: Mutex<Vec<String>>,
    chosen: Mutex<Vec<PathBuf>>,
}

impl Desktop for Desk {
    fn choose(&self) -> Vec<PathBuf> {
        std::mem::take(&mut self.chosen.lock().unwrap())
    }

    fn copy(&self, text: &str) -> bool {
        self.copied.lock().unwrap().push(text.into());
        true
    }
}

/// A folder that goes with the test.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Folder {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("sendlink-{}-{n}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        Folder(path)
    }

    fn file(&self, name: &str, bytes: usize) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, content(bytes)).unwrap();
        path
    }

    fn data(&self) -> PathBuf {
        let data = self.0.join("data");
        std::fs::create_dir_all(&data).unwrap();
        data
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Does it to a file that is being sent: nobody else may while a part of it is read.
fn between_parts(change: impl Fn() -> std::io::Result<()>) {
    const SHARING_VIOLATION: i32 = 32;
    let end = Instant::now() + LONG;
    while let Err(e) = change() {
        let busy = e.raw_os_error() == Some(SHARING_VIOLATION);
        assert!(busy && Instant::now() < end, "{e}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// No part is like another.
fn content(bytes: usize) -> Vec<u8> {
    let word = |i: usize| (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15).to_le_bytes();
    let mut all: Vec<u8> = (0..bytes.div_ceil(8)).flat_map(word).collect();
    all.truncate(bytes);
    all
}

/// FinalTools and the person.
struct Panel {
    plugin: SendLink,
    desk: Arc<Desk>,
    books: Arc<Mutex<Books>>,
    tree: Option<Tree>,
    notices: Vec<String>,
    /// The passes that were asked for and not answered.
    asked: Vec<RequestId>,
    sign_ins: usize,
    gauges: Vec<usize>,
}

impl Panel {
    fn start(fake: &Fake, dir: &Folder) -> Panel {
        let desk = Arc::<Desk>::default();
        let plugin = SendLink::with(fake.site(), desk.clone());
        plugin.hub.started(Host::default().remote(), dir.data());
        Panel {
            plugin,
            desk,
            books: fake.books.clone(),
            tree: None,
            notices: vec![],
            asked: vec![],
            sign_ins: 0,
            gauges: vec![],
        }
    }

    fn open(fake: &Fake, dir: &Folder, account: AccountState) -> Panel {
        let mut panel = Panel::start(fake, dir);
        panel.summon(Some(account));
        panel
    }

    fn summon(&mut self, account: Option<AccountState>) {
        let (api, record, app) = (2, None, None);
        self.tell(ToPlugin::Open {
            api,
            record,
            app,
            account,
            answer: None,
        });
    }

    fn tell(&mut self, message: ToPlugin) {
        deliver(&mut self.plugin, message, &[]);
        self.look();
    }

    fn event(&mut self, event: Event) {
        self.tell(ToPlugin::Event { event });
    }

    fn press(&mut self, id: &str) {
        let node = self.tree().find(id).map(|n| n.kind.clone());
        let Some(Kind::Button { enabled: true, .. }) = node else {
            panic!("no button {id}: {node:?}")
        };
        self.event(Event::Clicked { id: id.into() });
    }

    fn drop(&mut self, paths: &[&Path]) {
        let file = |path: &&Path| DroppedFile {
            file: FileId(1),
            name: String::new(),
            size: 0,
            path: Some(path.to_str().unwrap().into()),
        };
        let files = paths.iter().map(file).collect();
        let id = "files".into();
        self.event(Event::Dropped { id, files });
    }

    fn look(&mut self) {
        for (message, _) in sent() {
            match message {
                FromPlugin::Ui { tree } => {
                    tree.check().unwrap();
                    self.tree = Some(tree);
                }
                FromPlugin::Notify { text, .. } => self.notices.push(text),
                FromPlugin::Pass { request } => self.asked.push(request),
                FromPlugin::SignIn => self.sign_ins += 1,
                FromPlugin::Gauges { gauges } => self.gauges.push(gauges.len()),
                other => panic!("{other:?}"),
            }
        }
    }

    /// What FinalTools answers to a pass that was asked for.
    fn answer(&mut self, outcome: PassOutcome) {
        let request = self.asked.remove(0);
        let mut pass = String::new();
        if matches!(outcome, PassOutcome::Granted { .. }) {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            pass = format!("ysp_{}", NEXT.fetch_add(1, Ordering::Relaxed));
            self.books.lock().unwrap().passes.insert(pass.clone());
        }
        let message = ToPlugin::Pass { request, outcome };
        deliver(&mut self.plugin, message, pass.as_bytes());
        self.look();
    }

    /// Lets what goes on by itself go on for so long, with no pass given.
    fn wait(&mut self, millis: u64) {
        std::thread::sleep(Duration::from_millis(millis));
        self.look();
    }

    fn sign(&mut self, account: AccountState) {
        self.tell(ToPlugin::Account { account });
    }

    /// Open, with the list there.
    fn listed(fake: &Fake, dir: &Folder) -> Panel {
        let mut p = Panel::open(fake, dir, AccountState::Ready);
        p.until("the list", |p| p.plugin.hub.lock().listed.is_some());
        p
    }

    /// Waits for it, and gives a pass whenever one is asked for.
    fn until(&mut self, what: &str, done: impl Fn(&Panel) -> bool) {
        let end = Instant::now() + LONG;
        loop {
            self.look();
            if done(self) {
                return;
            }
            let shown = self.tree.as_ref().map(words);
            assert!(Instant::now() < end, "{what}: {shown:?} {:?}", self.notices);
            if !self.asked.is_empty() {
                self.answer(PassOutcome::Granted { seconds: 3_600 });
                continue;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn tree(&self) -> &Tree {
        self.tree.as_ref().expect("a tree")
    }

    fn says(&self, words_: &str) -> bool {
        self.tree
            .as_ref()
            .is_some_and(|t| words(t).contains(words_))
    }

    fn rows(&self, id: &str) -> &[ListRow] {
        match self.tree().find(id).map(|n| &n.kind) {
            Some(Kind::List { rows }) => rows,
            _ => &[],
        }
    }

    fn copied(&self) -> Vec<String> {
        self.desk.copied.lock().unwrap().clone()
    }

    fn send(&mut self, paths: &[&Path]) {
        self.drop(paths);
        self.until("the files are on the ticket", |p| {
            p.tree().find("days").is_some()
        });
        self.press("main");
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        // Its threads end, and with them the connections.
        self.plugin.hub.lock().job = None;
    }
}

fn words(tree: &Tree) -> String {
    fn of(kind: &Kind, all: &mut Vec<String>) {
        match kind {
            Kind::Column { children } | Kind::Row { children } => {
                children.iter().for_each(|c| of(&c.kind, all));
            }
            Kind::Text { text, .. } => all.push(text.clone()),
            Kind::Button { label, .. } => all.push(format!("[{label}]")),
            Kind::List { rows } => all.extend(rows.iter().map(|r| r.title.clone())),
            _ => {}
        }
    }
    let mut all = Vec::new();
    of(&tree.root.kind, &mut all);
    all.join(" | ")
}

#[test]
fn files_become_a_link_that_is_copied() {
    let (fake, dir) = (Fake::new(), Folder::new());
    let mut p = Panel::open(&fake, &dir, AccountState::Ready);
    assert!(p.says("把文件放上来 | 变成一条链接"));
    let bytes = 40 * PART + 11;
    let (a, b) = (dir.file("成片.mov", bytes), dir.file("空.txt", 0));
    dir.file("照片/1.jpg", PART);
    dir.file("照片/里面/2.jpg", 5);
    p.drop(&[&a, &b, &dir.0.join("照片")]);
    p.until("four files", |p| p.says("4 个文件"));
    let chosen = |id: &str, option: &str| Event::Chosen {
        id: id.into(),
        option: option.into(),
    };
    p.event(chosen("days", "7"));
    p.event(chosen("max", "5"));
    let (id, value) = ("password".into(), "芝麻".into());
    p.event(Event::Changed { id, value });
    p.event(Event::Entered {
        text: String::new(),
    });
    p.until("the link", |p| p.says("链接已复制"));
    assert_eq!(p.copied(), [fake.link("send0")]);
    {
        let books = fake.books();
        let send = &books.sends[0].1;
        let names: Vec<&str> = send.files.iter().map(|f| f.0.as_str()).collect();
        assert_eq!(
            names,
            ["成片.mov", "空.txt", "照片/1.jpg", "照片/里面/2.jpg"]
        );
        assert_eq!(send.whole(0), content(bytes));
        assert_eq!((send.whole(2), send.whole(3)), (content(PART), content(5)));
        assert_eq!(send.title, "成片.mov 等 4 个");
        let asked = &send.asked;
        assert_eq!(
            (&asked["days"], &asked["maxDownloads"], &asked["password"]),
            (&json!(7), &json!(5), &json!("芝麻"))
        );
    }
    assert_eq!(fake.puts(), 43, "nothing is sent twice");
    assert!(kept::load(&dir.data()).is_none());
    // Its days can still be changed, and it is a stub once another is begun.
    p.event(chosen("done-days", "1"));
    p.until("told", |p| p.notices.iter().any(|n| n.starts_with("好了")));
    assert_eq!(fake.books().sends[0].1.days, 1);
    assert!(p.rows("kept").is_empty());
    p.press("another");
    assert!(p.says("把文件放上来"));
    p.until("a stub", |p| !p.rows("kept").is_empty());
    assert_eq!(p.rows("kept")[0].title, "成片.mov 等 4 个");
    p.event(Event::RowClicked {
        list: "kept".into(),
        row: "send0".into(),
    });
    p.until("copied once more", |p| p.copied().len() == 2);
}

#[test]
fn a_part_that_breaks_off_is_sent_again_and_nothing_else() {
    let (fake, dir) = (Fake::new(), Folder::new());
    // All that go at the same time: one alone would not be worth a word.
    fake.books().cuts = (4, 1_000);
    let mut p = Panel::open(&fake, &dir, AccountState::Ready);
    let bytes = 70 * PART;
    p.send(&[&dir.file("a.bin", bytes)]);
    p.until("it is said", |p| {
        p.says("网络断了，已传的") && p.says("立即重试")
    });
    p.press("main");
    p.until("the link", |p| p.says("链接已复制"));
    let books = fake.books();
    assert_eq!(books.sends[0].1.whole(0), content(bytes));
    let puts = books.asked.iter().filter(|a| a.starts_with("PUT")).count();
    assert_eq!(puts, 70, "those that were cut were never whole");
}

#[test]
fn it_goes_on_after_the_program_was_started_again() {
    let (fake, dir) = (Fake::new(), Folder::new());
    let mut p = Panel::open(&fake, &dir, AccountState::Ready);
    fake.books().slow = Duration::from_millis(20);
    let (a, b) = (dir.file("a.bin", PART), dir.file("b.bin", 90 * PART));
    p.send(&[&a, &b]);
    p.until("some of it", |_| fake.puts() > 8);
    p.tell(ToPlugin::Close);
    // The computer is off: nothing more of the first process arrives.
    p.plugin.quit(&mut Host::default());
    p.plugin.hub.lock().job = None;
    std::thread::sleep(Duration::from_millis(200));
    p.look();
    fake.books().slow = Duration::ZERO;
    let disk = std::fs::read(dir.data().join("going.bin")).unwrap();
    assert!(
        !String::from_utf8_lossy(&disk).contains("a.bin"),
        "encrypted"
    );

    let mut p = Panel::start(&fake, &dir);
    p.until("it is through, with no panel", |p| !p.notices.is_empty());
    assert!(
        p.tree.is_none() && p.copied().is_empty(),
        "the clipboard is the person's"
    );
    assert_eq!(p.gauges.last(), Some(&1));
    assert_eq!(fake.puts(), 91, "nothing is sent twice");
    assert_eq!(fake.books().sends[0].1.whole(1), content(90 * PART));
    p.summon(Some(AccountState::Ready));
    assert!(p.says("链接好了") && p.says("复制链接"));
    p.press("main");
    p.until("copied", |p| p.says("链接已复制"));
    assert_eq!(p.gauges.last(), Some(&0));
}

#[test]
fn the_person_signs_in_and_allows_it_first() {
    let (fake, dir) = (Fake::new(), Folder::new());
    let mut p = Panel::open(&fake, &dir, AccountState::Out);
    assert!(p.says("登录就能发") && p.asked.is_empty());
    p.drop(&[&dir.file("a.txt", 5)]);
    p.until("kept meanwhile", |p| p.says("放好的 1 个文件都还在"));
    p.press("main");
    assert_eq!(p.sign_ins, 1);
    let account = |account| ToPlugin::Account { account };
    p.tell(account(AccountState::Waiting));
    assert!(p.says("去浏览器里按「允许」"));
    p.tell(account(AccountState::Ask));
    assert!(
        p.says("1 个文件") && p.asked.is_empty(),
        "nobody is asked before they do something"
    );
    p.press("main");
    assert_eq!(p.asked.len(), 1);
    p.answer(PassOutcome::Declined);
    assert!(p.says("你没有允许") && p.says("[生成链接]"));
    p.press("main");
    p.answer(PassOutcome::Again);
    assert!(p.says("重新登录一次"));
    p.press("main");
    assert_eq!(p.sign_ins, 2);
    p.tell(account(AccountState::Waiting));
    p.tell(account(AccountState::Ask));
    p.press("main");
    p.until("the link", |p| p.says("链接已复制"));
}

#[test]
fn an_older_finaltools_is_said_to_be_one() {
    let (fake, dir) = (Fake::new(), Folder::new());
    let mut p = Panel::start(&fake, &dir);
    p.summon(None);
    assert!(p.says("先更新 FinalTools"));
    p.drop(&[&dir.file("a.txt", 5)]);
    p.event(Event::Entered {
        text: String::new(),
    });
    std::thread::sleep(Duration::from_millis(50));
    p.look();
    assert!(
        p.asked.is_empty() && p.sign_ins == 0,
        "it would end the plug-in"
    );
}

#[test]
fn a_pass_that_ends_on_the_way_is_followed_by_another() {
    let (fake, dir) = (Fake::new(), Folder::new());
    let mut p = Panel::open(&fake, &dir, AccountState::Ready);
    fake.books().slow = Duration::from_millis(10);
    p.send(&[&dir.file("a.bin", 100 * PART)]);
    p.until("some of it", |_| fake.puts() > 4);
    // Taken back: what was given is no good either, for this test.
    fake.books().passes.clear();
    let end = Instant::now() + LONG;
    while p.asked.is_empty() {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(5));
        p.look();
    }
    p.tell(ToPlugin::Account {
        account: AccountState::Ask,
    });
    p.answer(PassOutcome::Declined);
    assert!(p.says("需要你允许") && p.says("[继续传]"));
    std::thread::sleep(Duration::from_millis(400));
    p.look();
    assert!(p.asked.is_empty(), "not asked for by itself");
    p.press("main");
    assert_eq!(p.asked.len(), 1);
    p.until("the link", |p| p.says("链接已复制"));
    assert_eq!(fake.puts(), 100);
}

#[test]
fn what_was_called_off_goes_from_the_site_and_the_files_stay() {
    let (fake, dir) = (Fake::new(), Folder::new());
    let mut p = Panel::open(&fake, &dir, AccountState::Ready);
    fake.books().slow = Duration::from_millis(50);
    p.send(&[&dir.file("a.bin", 100 * PART)]);
    p.until("on its way", |p| p.says("正在传") && fake.puts() > 0);
    p.drop(&[&dir.file("b.bin", 5)]);
    p.until("the next one", |p| p.says("下一张 | 1 个文件，5 B"));
    p.press("stop");
    p.press("go-on");
    p.press("stop");
    p.press("call-off");
    assert!(
        p.says("1 个文件 | 7 MB") || p.says("1 个文件 | 6.6 MB"),
        "{}",
        words(p.tree())
    );
    p.until("gone there", |_| fake.books().sends.is_empty());
    assert!(kept::load(&dir.data()).is_none());
}

#[test]
fn a_file_that_changed_is_not_sent_as_if_it_had_not() {
    let (fake, dir) = (Fake::new(), Folder::new());
    let mut p = Panel::open(&fake, &dir, AccountState::Ready);
    fake.books().slow = Duration::from_millis(30);
    let file = dir.file("a.bin", 60 * PART);
    p.send(&[&file]);
    p.until("on its way", |_| fake.puts() > 2);
    between_parts(|| std::fs::write(&file, b"another"));
    p.until("it is said", |p| p.says("「a.bin」在传的时候被改了"));
    p.until("nobody gets a mixture", |_| fake.books().sends.is_empty());
    assert!(kept::load(&dir.data()).is_none());
    p.until("the file as it is now", |p| p.says("1 个文件 | 7 B"));
    p.press("main");
    p.until("the link", |p| p.says("链接已复制"));
    assert_eq!(fake.books().sends[0].1.whole(0), b"another");
}

#[test]
fn a_file_that_changed_since_it_was_handed_over_is_asked_about() {
    let (fake, dir) = (Fake::new(), Folder::new());
    let mut p = Panel::open(&fake, &dir, AccountState::Ask);
    let file = dir.file("a.txt", 5);
    p.send(&[&file]);
    assert_eq!(p.asked.len(), 1);
    std::fs::write(&file, b"another").unwrap();
    p.until("it is said", |p| {
        p.says("「a.txt」刚被改过") && p.says("1 个文件 | 7 B")
    });
    assert!(fake.books().sends.is_empty());
    p.press("main");
    p.until("the link", |p| p.says("链接已复制"));
    assert_eq!(fake.books().sends[0].1.whole(0), b"another");
}

#[test]
fn what_one_account_agreed_to_is_not_for_the_next() {
    let (fake, dir) = (Fake::new(), Folder::new());
    fake.books().used = 2_000_000_000;
    let mut p = Panel::open(&fake, &dir, AccountState::Ask);
    p.send(&[&dir.file("a.txt", 5)]);
    p.until("it is said", |p| p.says("再按一次就先删掉你最早发的"));
    p.sign(AccountState::Out);
    p.sign(AccountState::Ask);
    p.press("main");
    p.until("said anew", |p| p.says("再按一次就先删掉你最早发的"));
    p.wait(50);
    assert!(fake.books().sends.is_empty());
}

#[test]
fn a_file_somebody_writes_to_is_waited_for() {
    let (fake, dir) = (Fake::new(), Folder::new());
    let mut p = Panel::open(&fake, &dir, AccountState::Ready);
    let file = dir.file("a.bin", PART);
    let writer = std::fs::OpenOptions::new().append(true).open(&file);
    p.send(&[&file]);
    p.until("it is said", |p| {
        p.says("「a.bin」正被别的程序打开") && p.says("等文件关掉")
    });
    drop(writer.unwrap());
    p.press("main");
    p.until("the link", |p| p.says("链接已复制"));
    // One that is gone is not another by that: it may come back.
    p.press("another");
    fake.books().slow = Duration::from_millis(30);
    let (file, aside) = (dir.file("b.bin", 60 * PART), dir.0.join("c.bin"));
    p.send(&[&file]);
    p.until("on its way", |_| fake.puts() > 3);
    between_parts(|| std::fs::rename(&file, &aside));
    p.until("it is said", |p| p.says("找不到「b.bin」"));
    std::fs::rename(&aside, &file).unwrap();
    fake.books().slow = Duration::ZERO;
    p.press("main");
    p.until("the link", |p| p.says("链接已复制"));
    assert_eq!(fake.puts(), 61, "nothing is sent twice");
}

#[test]
fn nothing_goes_for_a_new_one_before_that_was_said() {
    let (fake, dir) = (Fake::new(), Folder::new());
    fake.books().used = 2_000_000_000;
    // Before the first leave nobody knows how much there is.
    let mut p = Panel::open(&fake, &dir, AccountState::Ask);
    let made = || fake.books().asked.iter().any(|a| a == "POST /api/send");
    p.send(&[&dir.file("a.txt", 5)]);
    p.until("it is said", |p| p.says("再按一次就先删掉你最早发的"));
    p.wait(50);
    assert!(!made() && p.says("[生成链接]"));
    p.press("main");
    p.until("the link", |p| p.says("链接已复制"));
    // With the panel gone it is told.
    p.press("another");
    p.drop(&[&dir.file("c.txt", 5)]);
    p.until("a file", |p| p.says("1 个文件"));
    p.plugin.hub.lock().listed = None;
    p.press("main");
    p.tell(ToPlugin::Close);
    p.until("told", |p| {
        p.notices.iter().any(|n| n.starts_with("还没有发出去"))
    });
    p.summon(Some(AccountState::Ready));
    p.press("main");
    p.until("the link", |p| p.says("链接已复制"));
    // What the ticket says by itself is not asked once more.
    p.press("another");
    p.drop(&[&dir.file("b.txt", 5)]);
    p.until("it is said", |p| p.says("会先删掉你最早发的"));
    p.press("main");
    p.until("the link", |p| p.says("链接已复制"));
}

#[test]
fn what_was_asked_for_before_a_sign_out_is_not_shown_after() {
    let (fake, dir) = (Fake::new(), Folder::new());
    let old = Stored {
        title: "旧的".into(),
        files: vec![("a".into(), 5)],
        ready: true,
        ..Stored::default()
    };
    fake.books().sends = vec![("old".into(), old)];
    fake.books().late = Duration::from_millis(200);
    let mut p = Panel::open(&fake, &dir, AccountState::Ready);
    p.answer(PassOutcome::Granted { seconds: 3_600 });
    p.sign(AccountState::Out);
    p.wait(400);
    assert!(p.says("登录就能发") && p.rows("kept").is_empty());
    fake.books().late = Duration::ZERO;
    p.sign(AccountState::Ready);
    p.until("the list", |p| p.rows("kept").len() == 1);
    // A link that came only then is nobody's.
    p.drop(&[&dir.file("a.txt", 5)]);
    p.until("a file", |p| p.says("1 个文件"));
    fake.books().late = Duration::from_millis(200);
    p.press("main");
    p.sign(AccountState::Out);
    p.wait(400);
    assert!(p.says("放好的 1 个文件都还在"));
    assert_eq!(fake.books().sends.len(), 1);
}

#[test]
fn a_site_that_takes_no_pass_is_not_asked_for_ever() {
    let (fake, dir) = (Fake::new(), Folder::new());
    let mut p = Panel::listed(&fake, &dir);
    p.drop(&[&dir.file("a.txt", 5)]);
    p.until("a file", |p| p.says("1 个文件"));
    let no = ("POST /api/send", 401, r#"{"error":"unauthorized"}"#);
    fake.books().odd = vec![no; 5];
    p.press("main");
    p.until("it is said", |p| {
        p.says("登录失效了") && p.says("[生成链接]")
    });
    assert_eq!(fake.books().odd.len(), 3, "once more with another pass");
}

#[test]
fn what_waited_is_on_the_ticket_when_it_is_opened_again() {
    let (fake, dir) = (Fake::new(), Folder::new());
    let mut p = Panel::open(&fake, &dir, AccountState::Ready);
    fake.books().slow = Duration::from_millis(30);
    p.send(&[&dir.file("a.bin", 40 * PART)]);
    p.until("on its way", |p| p.says("正在传"));
    p.drop(&[&dir.file("b.bin", 5)]);
    p.until("the link", |p| p.says("链接已复制") && p.says("下一张"));
    p.tell(ToPlugin::Close);
    p.summon(Some(AccountState::Ready));
    assert!(p.says("1 个文件 | 5 B") && p.says("[生成链接]") && !p.says("下一张"));
}

#[test]
fn what_the_site_did_not_do_is_not_shown_as_done() {
    let (fake, dir) = (Fake::new(), Folder::new());
    let old = Stored {
        title: "没传完".into(),
        files: vec![("a".into(), 5)],
        ..Stored::default()
    };
    fake.books().sends = vec![("old".into(), old)];
    let mut p = Panel::open(&fake, &dir, AccountState::Ready);
    p.until("the list", |p| p.rows("kept").len() == 1);
    let (list, row) = ("kept".to_string(), "old".to_string());
    p.event(Event::RowClicked { list, row });
    p.wait(50);
    assert!(p.copied().is_empty(), "nobody can download it yet");

    let delete = Event::RowButton {
        list: "kept".into(),
        row: "old".into(),
        button: "delete".into(),
    };
    fake.books().odd = vec![("DELETE", 502, "")];
    p.event(delete.clone());
    p.until("told", |p| !p.notices.is_empty());
    assert_eq!(p.rows("kept").len(), 1);
    p.event(delete);
    p.until("gone", |p| p.rows("kept").is_empty());

    p.send(&[&dir.file("a.txt", 5)]);
    p.until("the link", |p| p.says("链接已复制"));
    let days = |p: &Panel| match p.tree().find("done-days").map(|n| n.kind.clone()) {
        Some(Kind::Select { chosen, .. }) => chosen,
        other => panic!("{other:?}"),
    };
    let seven = Event::Chosen {
        id: "done-days".into(),
        option: "7".into(),
    };
    fake.books().odd = vec![("PATCH", 502, "")];
    p.notices.clear();
    p.tree = None;
    p.event(seven.clone());
    assert_eq!(days(&p), "3", "drawn once more as it is");
    p.until("told", |p| !p.notices.is_empty());
    assert_eq!(days(&p), "3");
    p.event(seven);
    p.until("longer", |p| days(p) == "7");
}

#[test]
fn what_cannot_be_kept_is_said_and_tried_again() {
    let (fake, dir) = (Fake::new(), Folder::new());
    // In the way of the file that is written.
    let block = dir.data().join("going.new");
    std::fs::create_dir(&block).unwrap();
    fake.books().slow = Duration::from_millis(200);
    let mut p = Panel::open(&fake, &dir, AccountState::Ready);
    p.send(&[&dir.file("a.bin", 200 * PART)]);
    p.until("it is said", |p| {
        p.notices.iter().any(|n| n.starts_with("进度存不下来"))
    });
    assert!(kept::load(&dir.data()).is_none());
    std::fs::remove_dir(&block).unwrap();
    p.until("kept", |_| kept::load(&dir.data()).is_some());
    fake.books().slow = Duration::ZERO;
    p.until("the link", |p| p.says("链接已复制"));
}

#[test]
fn what_the_site_cleared_away_is_said_and_can_be_sent_anew() {
    let (fake, dir) = (Fake::new(), Folder::new());
    let mut p = Panel::open(&fake, &dir, AccountState::Ready);
    fake.books().slow = Duration::from_millis(10);
    p.send(&[&dir.file("a.bin", 80 * PART)]);
    p.until("on its way", |_| fake.puts() > 2);
    fake.books().sends.clear();
    p.until("it is said", |p| {
        p.says("之前传的已经被清掉了") || p.says("等服务器回应")
    });
    if p.says("等服务器回应") {
        p.press("main");
        p.until("it is said", |p| p.says("之前传的已经被清掉了"));
    }
    fake.books().slow = Duration::ZERO;
    p.press("main");
    p.until("the link", |p| p.says("链接已复制"));
}

#[test]
fn the_site_says_no_in_words() {
    let (fake, dir) = (Fake::new(), Folder::new());
    let mut p = Panel::open(&fake, &dir, AccountState::Ready);
    p.until("the list", |p| {
        p.asked.is_empty() && !fake.books().asked.is_empty()
    });
    p.drop(&[&dir.file("a.txt", 5)]);
    p.until("a file", |p| p.says("1 个文件"));
    for (status, body, said) in [
        (507, r#"{"error":"full"}"#, "服务器现在满了"),
        (429, r#"{"error":"tooMany"}"#, "今天的次数用完了"),
        (413, r#"{"error":"tooBig"}"#, "一次最多发 2 GB"),
        (502, "<html>", "服务器暂时没有回应"),
    ] {
        fake.books().odd = vec![("POST /api/send", status, body)];
        p.press("main");
        p.until(said, |p| p.says(said) && p.says("[生成链接]"));
    }
    fake.books().down = true;
    p.press("main");
    p.until("no connection", |p| p.says("连不上 yohaneowo.com"));
    let mut books = fake.books();
    (books.down, books.removed) = (false, vec!["旧的.zip"]);
    drop(books);
    p.press("main");
    p.until("the link", |p| p.says("链接已复制"));
    assert!(p
        .notices
        .iter()
        .any(|n| n.contains("删掉了最旧的：旧的.zip")));
}

#[test]
fn a_stub_is_deleted_once_that_was_said_twice() {
    let (fake, dir) = (Fake::new(), Folder::new());
    let send = |title: &str| Stored {
        title: title.into(),
        files: vec![("a".into(), 5)],
        ready: true,
        ..Stored::default()
    };
    let names = ["一", "二", "三", "四", "五", "六"];
    let sends = names.iter().enumerate();
    let sends = sends.map(|(i, name)| (format!("id{i}"), send(name)));
    fake.books().sends = sends.collect();
    let mut p = Panel::open(&fake, &dir, AccountState::Ready);
    p.until("five of six", |p| {
        p.rows("kept").len() == 5 && p.says("[全部 6 个]")
    });
    p.press("all");
    assert_eq!(
        (p.rows("kept").len(), p.tree().find("main").is_none()),
        (6, true)
    );
    let button = |row: &str, button: &str| Event::RowButton {
        list: "kept".into(),
        row: row.into(),
        button: button.into(),
    };
    let row = p.rows("kept")[0].id.clone();
    p.event(button(&row, "ask"));
    let labels: Vec<&str> = p.rows("kept")[0]
        .buttons
        .iter()
        .map(|b| b.label.as_str())
        .collect();
    assert_eq!(labels, ["确定删除", "留着"]);
    p.event(button(&row, "leave"));
    assert_eq!(p.rows("kept")[0].buttons.len(), 3);
    p.event(button(&row, "ask"));
    p.event(button(&row, "delete"));
    p.until("told", |p| {
        p.notices.iter().any(|n| n.starts_with("已删除"))
    });
    assert_eq!(fake.books().sends.len(), 5);
    p.press("back");
    assert!(p.says("把文件放上来"));
}

#[test]
fn too_much_is_not_sent() {
    let (fake, dir) = (Fake::new(), Folder::new());
    let mut p = Panel::open(&fake, &dir, AccountState::Ready);
    for i in 0..501 {
        dir.file(&format!("很多/{i}.txt"), 1);
    }
    p.drop(&[&dir.0.join("很多")]);
    p.until("too many", |p| p.says("太多了，一次最多发 500 个文件"));
    assert!(p.says("还有 494 个"));
    p.event(Event::Entered {
        text: String::new(),
    });
    p.event(Event::RowButton {
        list: "names".into(),
        row: "0".into(),
        button: "drop".into(),
    });
    assert!(p.says("500 个文件") && !p.says("太多了"));
    assert!(!fake.books().asked.iter().any(|a| a.starts_with("POST")));
}

/// Drawn on this thread, so that nothing else is in English for it.
#[test]
fn all_of_it_is_in_english_too() {
    lang::with(lang::Lang::En, || {
        let (fake, dir) = (Fake::new(), Folder::new());
        // No pass is given: nothing goes on by itself.
        let mut p = Panel::open(&fake, &dir, AccountState::Out);
        let shows = |p: &mut Panel, set: &dyn Fn(&mut State), says: &[&str]| {
            p.plugin.hub.change(|s| set(s));
            p.look();
            let all = format!("{:?}", p.tree());
            assert!(!lang::has_chinese(&all), "{all}");
            // There is room for about so many letters.
            if let Some(Kind::Text { text, .. }) = p.tree().find("title").map(|n| &n.kind) {
                assert!(text.chars().count() < 20, "{text}");
            }
            for words in says {
                assert!(all.contains(words), "{words} in {all}");
            }
        };
        let item = |n: u64| Item {
            path: format!("{n}.txt").into(),
            name: format!("{n}.txt"),
            bytes: 1_000_000,
            changed: 0,
        };
        let files = |n: u64| (1..=n).map(item).collect::<Vec<_>>();
        shows(&mut p, &|_| (), &["Sign in to send", "Sign In"]);
        shows(&mut p, &|s| s.files = files(1), &["Your file is ready"]);
        let two = ["Your 2 files are ready"];
        shows(&mut p, &|s| s.files = files(2), &two);
        shows(&mut p, &|s| s.again = true, &["Sign in again in your"]);
        let waiting = |s: &mut State| s.account = Some(AccountState::Waiting);
        shows(&mut p, &waiting, &["Click Allow", "Reopen Page"]);
        shows(&mut p, &|s| s.account = None, &["Update FinalTools"]);
        let ready = |s: &mut State| (s.account, s.again) = (Some(AccountState::Ask), false);
        shows(
            &mut p,
            &ready,
            &["2 files", "Create Link", "1 day", "3 days"],
        );
        let none = |s: &mut State| s.files.clear();
        shows(&mut p, &none, &["Add your files", "Drop files here"]);

        // What can be wrong with it.
        let over = |s: &mut State| s.files = files(501);
        let many = "Too many files. You can send up to 500 at a time.";
        shows(&mut p, &over, &[many, "494 more"]);
        let outcomes = [
            PassOutcome::Declined,
            PassOutcome::Out,
            PassOutcome::Again,
            PassOutcome::Refused,
            PassOutcome::Unavailable,
            PassOutcome::Unreachable,
        ];
        let nos = [
            No::Unreachable,
            No::Pass,
            No::Gone,
            No::TooBig,
            No::Full,
            No::TooMany,
            No::Slow,
            No::Broken,
        ];
        let names = [Said::Missing, Said::Other, Said::OtherSince];
        let said = outcomes.map(Said::NoPass).into_iter();
        let said = said.chain(nos.map(Said::No));
        let said = said.chain(names.map(|of| of("a.txt".into())));
        for said in said.chain([Said::Cleared]) {
            assert!(!said.words(Limits::default()).is_empty());
            let set = |s: &mut State| (s.files, s.said) = (files(1), Some(said.clone()));
            shows(&mut p, &set, &[&said.words(Limits::default())]);
        }

        // On its way, and through.
        let kept = Kept {
            id: "a".into(),
            link: "https://yohaneowo.com/s/a".into(),
            title: "1.txt and 1 more".into(),
            days: 1,
            items: files(2),
            done: vec![true, false],
        };
        assert_eq!(files::title(&kept.items), kept.title);
        let new = New {
            title: String::new(),
            days: 1,
            password: Some("x".into()),
            max_downloads: Some(5),
            files: vec![],
        };
        let job = |s: &mut State| {
            let job = Job::new(kept.clone(), u64::MAX);
            (s.job, s.fixed) = (Some(job), Some(Fixed::of(&new)));
            (s.next, s.said) = (files(3), None);
        };
        let going = [
            "Sending 50%",
            "1 MB of 2 MB",
            "Kept for 1 day",
            "Up to 5 downloads",
            "Has a password",
            "3 files, 3 MB",
        ];
        shows(&mut p, &job, &going);
        for (why, says) in [
            (Why::Net, "The connection was lost. The 1 MB already"),
            (Why::Site, "No response yet"),
            (Why::Today, "Daily limit reached"),
            (Why::Pass, "Permission needed"),
            (Why::File("a".into()), "Couldn’t find “a”"),
            (Why::InUse("a".into()), "“a” is open in another app"),
        ] {
            let hold = |s: &mut State| {
                let mut job = Job::new(kept.clone(), u64::MAX);
                // What is not worth a word the first time.
                for _ in 0..3 {
                    job.pause(why.clone(), Instant::now());
                }
                s.job = Some(job);
            };
            shows(&mut p, &hold, &[says]);
        }
        shows(
            &mut p,
            &|s| s.sure = true,
            &["Keep Sending", "Stop Sending"],
        );
        let at = |hours: i64| {
            let at = crate::job::unix_now() + hours * 3_600 + 600;
            let days = at.div_euclid(86_400);
            // Counted up from a day that is known.
            let (mut y, mut left) = (1970, days);
            let long = |y: i64| y % 4 == 0;
            while left >= 365 + i64::from(long(y)) {
                left -= 365 + i64::from(long(y));
                y += 1;
            }
            let mut m = 0;
            let of = [
                31,
                28 + i64::from(long(y)),
                31,
                30,
                31,
                30,
                31,
                31,
                30,
                31,
                30,
            ];
            while m < of.len() && left >= of[m] {
                left -= of[m];
                m += 1;
            }
            let s = at.rem_euclid(86_400);
            let (h, min) = (s / 3_600, s % 3_600 / 60);
            format!("{y}-{:02}-{:02}T{h:02}:{min:02}:00.000Z", m + 1, left + 1)
        };
        let sent = |id: &str, state: &str, hours: i64, downloads, max_downloads| Sent {
            id: id.into(),
            title: id.into(),
            state: state.into(),
            bytes: 5,
            expires_at: at(hours),
            downloads,
            max_downloads,
        };
        let sends = vec![
            sent("b", "ready", 1, 1, None),
            sent("c", "ready", 0, 1, Some(5)),
            sent("d", "ready", 72, 0, None),
            sent("e", "uploading", -2, 0, None),
            sent("f", "ready", 24, 1_200, None),
            sent("g", "ready", 24, 0, None),
        ];
        let list = |s: &mut State| {
            (s.job, s.sure) = (None, false);
            s.files = files(1);
            s.listed = Some(Listed {
                sends: sends.clone(),
                used: 2_000_000_000,
                limits: Limits::default(),
            });
        };
        let says = [
            "1 hour left",
            "1 download\"",
            "1/5 downloads",
            "Less than 1 hour left",
            "No downloads\"",
            "3 days left",
            "Not fully sent",
            "Expired",
            "1,200 downloads",
            "1 day left",
            "Show All 6",
            "Your oldest links will be deleted",
        ];
        shows(&mut p, &list, &says);
        let sure = |s: &mut State| (s.all, s.deleting) = (true, Some("b".into()));
        let says = ["Delete Permanently", "Sent, using 2 GB of 2 GB"];
        shows(&mut p, &sure, &says);
        assert_eq!(panel::lasts(&at(48)), "Done. The link expires in 2 days.");
        assert!(!lang::has_chinese(&p.notices.join("")));
    });
}

/// The store's pictures (docs/store.md), and a look at each state: `tools/shots.ps1`.
#[test]
#[ignore = "writes the panels for the store's pictures"]
fn store_shots() {
    use ft_plugin_run::shots::Shots;
    let Some(mut shots) = Shots::of("sendlink") else {
        return;
    };
    let (fake, dir) = (Fake::new(), Folder::new());
    let day = |days: i64| {
        let at = crate::job::unix_now() + days * 86_400 + 600;
        // Any time of the site's form does: the panel shows only how long is left.
        let (d, s) = (at.div_euclid(86_400), at.rem_euclid(86_400));
        let z = d + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let (d, m) = (doy - (153 * mp + 2) / 5 + 1, (mp + 2) % 12 + 1);
        let y = yoe + era * 400 + i64::from(m <= 2);
        format!(
            "{y:04}-{m:02}-{d:02}T{:02}:{:02}:00.000Z",
            s / 3_600,
            s % 3_600 / 60
        )
    };
    let one = |(id, title, bytes, days, downloads): (&str, &str, u64, i64, u32)| Sent {
        id: id.into(),
        title: title.into(),
        state: "ready".into(),
        bytes,
        expires_at: day(days),
        downloads,
        max_downloads: None,
    };
    let before = [
        (
            "a",
            lang::tr!("婚礼精选.zip", "Wedding Highlights.zip"),
            640_000_000,
            5,
            3,
        ),
        (
            "b",
            lang::tr!("提案_v3.pdf", "Proposal_v3.pdf"),
            48_000_000,
            0,
            1,
        ),
        (
            "c",
            lang::tr!("场地照片.zip", "Venue Photos.zip"),
            310_000_000,
            6,
            0,
        ),
        (
            "d",
            lang::tr!("采访原声.wav", "Interview.wav"),
            88_000_000,
            2,
            1,
        ),
        (
            "e",
            lang::tr!("合同扫描.pdf", "Signed Contract.pdf"),
            5_200_000,
            1,
            2,
        ),
        (
            "f",
            lang::tr!("配乐小样.wav", "Music Demo.wav"),
            31_000_000,
            3,
            0,
        ),
    ];
    let listed = Listed {
        sends: before.map(one).to_vec(),
        used: 1_122_200_000,
        limits: Limits::default(),
    };
    let mut p = Panel::open(&fake, &dir, AccountState::Ready);
    let mut shoot = |p: &mut Panel, name: &str| {
        p.plugin.hub.change(|s| s.listed = Some(listed.clone()));
        p.look();
        let tree = p.tree().clone();
        shots.take([(FromPlugin::Ui { tree }, vec![])]);
        shots.save(name, "");
    };
    shoot(&mut p, "idle");
    let names = [
        (lang::tr!("夜色.jpg", "Night.jpg"), 4_600_000),
        (lang::tr!("日落.jpg", "Sunset.jpg"), 6_200_000),
        (lang::tr!("成片_终版.mov", "Final Cut.mov"), 180_000_000),
        (lang::tr!("分镜表.pdf", "Shot List.pdf"), 914_000),
    ];
    let files: Vec<PathBuf> = names.iter().map(|(n, b)| dir.file(n, *b)).collect();
    let files: Vec<&Path> = files.iter().map(PathBuf::as_path).collect();
    p.drop(&files);
    p.until("the files", |p| p.says(lang::tr!("4 个文件", "4 files")));
    shoot(&mut p, "ready");
    fake.books().slow = Duration::from_millis(4);
    p.press("main");
    p.until("a part of it", |p| {
        p.says(lang::tr!("正在传 6", "Sending 6"))
    });
    shoot(&mut p, "sending");
    fake.books().down = true;
    p.until("a break", |p| {
        p.says(lang::tr!("网络断了", "The connection was lost"))
    });
    shoot(&mut p, "broken");
    fake.books().down = false;
    fake.books().slow = Duration::ZERO;
    p.press("main");
    p.until("the link", |p| {
        p.says(lang::tr!("链接已复制", "Link copied"))
    });
    p.plugin.hub.change(|s| {
        if let Some(done) = &mut s.done {
            done.link = "https://yohaneowo.com/s/k7Qm2XwRt9Bn".into();
        }
    });
    shoot(&mut p, "done");
    p.press("another");
    p.press("all");
    shoot(&mut p, "all");
    p.press("back");
    p.tell(ToPlugin::Account {
        account: AccountState::Out,
    });
    p.plugin.hub.change(|s| s.listed = None);
    p.look();
    let tree = p.tree().clone();
    shots.take([(FromPlugin::Ui { tree }, vec![])]);
    shots.save("login", "");
}
