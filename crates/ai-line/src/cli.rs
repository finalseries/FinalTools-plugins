//! The makers' own command-line programs, which answer in the panel with the sign-in they have themselves: Claude Code, Codex
//! and the Grok CLI. They are run as they are, and none of what they keep is read. None can do more than search the web, and
//! that only for a [`Task`] that needs it: what they have for files and commands is switched off, and what they ask leave for
//! is refused.
//!
//! One is started as soon as the panel may need it, which asks nothing and costs nothing, so that the first word comes in a
//! second or two after Enter. It ends with the panel, with a stop, and when another model is chosen; the next is then told what
//! was said before.
//!
//! What each speaks is in a module of its own, a [`Tongue`] that is given what the program says and does no more. The thread
//! that runs the program is here.

mod claude;
mod codex;
mod grok;

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::shot::Shot;
use crate::who::Who;
use crate::win;

/// How long a program has to be ready, and to say anything at all while it answers: a search is a long silence.
const READY: Duration = Duration::from_secs(30);
const SILENCE: Duration = Duration::from_secs(180);
/// How often the panel is told of new words at most.
const BEAT: Duration = Duration::from_millis(80);
/// Bytes of one line a program says.
const LONGEST: u64 = 8 << 20;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// A model a program offers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    pub id: String,
    pub name: String,
}

/// What comes of a program, in this order: it is ready, and then for each question words until it is done or lost.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    /// With the models it offers, or none when it does not say.
    Ready(Vec<Offer>),
    /// It searches the web.
    Looking,
    Words(String),
    Done,
    /// It came to a limit of its own before it had said all.
    Cut,
    /// It ends with this.
    Lost(Lost),
}

/// Why a program gave no answer, or not all of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lost {
    SignedOut,
    /// What the plan gives is used up for now.
    Spent,
    /// It would not start, or ended by itself: most likely it is too old for what it was started with.
    Ended,
    Silent,
    /// In its own words.
    Said(String),
    /// It wanted to use a tool it is not to have, such as one of a server the person has for their work.
    Tools,
}

/// What goes to a program and what it comes to, of one line it said.
#[derive(Debug, Default, PartialEq)]
struct Heard {
    say: Vec<Value>,
    told: Vec<Told>,
}

/// How one program is spoken with.
trait Tongue: Send {
    /// What is said first.
    fn hello(&mut self) -> Vec<Value>;
    /// Asks, with a picture in base64 where there is one. Only once it was ready, and has done with the question before.
    fn ask(&mut self, question: &str, picture: Option<&str>) -> Value;
    fn hear(&mut self, said: &Value, heard: &mut Heard);
}

/// What a program is there for, which it is told before the first question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Task {
    /// To answer a person's questions. It may search the web.
    Answer,
    /// To do with each text it is given what this says, and nothing else. It may use nothing at all. One line, for a program
    /// that is installed as a batch file takes no more, and without `"` and `%`, which mean something there.
    Work(String),
}

impl Task {
    fn manner(&self) -> String {
        match self {
            Task::Answer => answering(),
            Task::Work(manner) => manner.clone(),
        }
    }

    fn searches(&self) -> bool {
        *self == Task::Answer
    }
}

/// What it is started with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wish {
    pub who: Who,
    pub task: Task,
    /// Empty for the program's own choice.
    pub model: String,
    /// It is to think for longer.
    pub deep: bool,
    /// How long to wait before it is started, unless it is asked something: the person may be on the way to another.
    pub wait: Duration,
}

impl Wish {
    fn effort(&self) -> &'static str {
        if self.deep {
            "high"
        } else {
            "low"
        }
    }
}

/// A program that answers here. It ends when this is dropped.
pub trait Live: Send {
    /// `question` is the whole of the text, and the picture goes with it.
    fn ask(&self, question: String, shot: Option<Arc<Shot>>);
}

enum Into {
    Said(Value),
    /// It says no more.
    Closed,
    Ask(String, Option<Arc<Shot>>),
    End,
}

struct Line(Sender<Into>);

impl Live for Line {
    fn ask(&self, question: String, shot: Option<Arc<Shot>>) {
        let _ = self.0.send(Into::Ask(question, shot));
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        let _ = self.0.send(Into::End);
    }
}

/// What the person calls it.
pub fn name(who: Who) -> &'static str {
    match who {
        Who::Gemini => "",
        Who::Claude => "Claude Code",
        Who::ChatGpt => "Codex",
        Who::Grok => "Grok CLI",
    }
}

/// What is typed in a terminal to run it; none for one that has no program here. Google's, Antigravity, has: but a question
/// would be taken from what the person has for their work there.
pub fn command(who: Who) -> Option<&'static str> {
    match who {
        Who::Gemini => None,
        Who::Claude => Some("claude"),
        Who::ChatGpt => Some("codex"),
        Who::Grok => Some("grok"),
    }
}

/// As a terminal finds it, or where its installer puts it: FinalTools may have started before that changed the path.
pub fn find(who: Who) -> Option<PathBuf> {
    let under = |name: &str, rest: &str| Some(PathBuf::from(std::env::var_os(name)?).join(rest));
    let name = command(who)?;
    let own = match who {
        Who::ChatGpt => under("LOCALAPPDATA", r"Programs\OpenAI\Codex\bin"),
        Who::Grok => under("USERPROFILE", r".grok\bin"),
        _ => under("USERPROFILE", r".local\bin"),
    };
    let path = std::env::var_os("PATH").unwrap_or_default();
    let folders = std::env::split_paths(&path)
        .chain(own)
        .chain(under("APPDATA", "npm"));
    folders
        // Not one that depends on where this runs.
        .filter(|folder| folder.is_absolute())
        .flat_map(|folder| ["exe", "cmd"].map(|kind| folder.join(format!("{name}.{kind}"))))
        .find(|program| program.is_file())
}

/// What one that answers questions is told. One line, as in [`Task::Work`].
fn answering() -> String {
    let [year, month, day] = win::today();
    format!(
        "You answer questions typed into a small panel on the user's desktop. Today is {year}-{month:02}-{day:02}. \
         Answer in the language of the question. Begin with the answer itself; be brief unless more is asked for. \
         Search the web when the answer may have changed since you were trained, and link what you rely on. \
         Use simple Markdown: no tables, images or LaTeX. \
         A question may come with a picture of a part of the user's screen: say what it means to them, not only what it shows. \
         You have no files, commands or other tools; do not offer to use any."
    )
}

/// Starts `program` in `folder`, which is the plug-in's own, so that it takes no project's settings for its own. `tell`
/// hears what comes of it, on a thread of this one's, and says whether to go on.
pub fn start(
    program: PathBuf,
    folder: PathBuf,
    wish: Wish,
    tell: impl FnMut(Told) -> bool + Send + 'static,
) -> Box<dyn Live> {
    let (send, orders) = channel();
    let back = send.clone();
    std::thread::spawn(move || {
        let wait = wish.wait;
        let begin = || {
            let (command, tongue) = prepare(&program, &folder, &wish)?;
            Some((Talk::start(command, back)?, tongue))
        };
        run(&orders, wait, READY, begin, tell);
    });
    Box::new(Line(send))
}

fn prepare(program: &Path, folder: &Path, wish: &Wish) -> Option<(Command, Box<dyn Tongue>)> {
    let _ = std::fs::create_dir_all(folder);
    match wish.who {
        Who::Claude => claude::start(program, folder, wish),
        Who::ChatGpt => codex::start(program, folder, wish),
        Who::Grok => grok::start(program, folder, wish),
        Who::Gemini => None,
    }
}

/// The plan of whoever is signed in to `program`: its name, empty for none, or nothing when it does not say. It is asked for
/// that alone, and no model hears of it.
pub fn plan(program: &Path, folder: &Path, who: Who) -> Option<String> {
    let wish = Wish {
        who,
        task: Task::Answer,
        model: String::new(),
        deep: false,
        wait: Duration::ZERO,
    };
    // Another folder than that of one that answers meanwhile, which has files of the same names in it.
    let (command, _) = prepare(program, &folder.join("plan"), &wish)?;
    let (tell, said) = channel();
    let mut talk = Talk::start(command, tell)?;
    for line in plan_lines(who) {
        talk.say(&line);
    }
    let until = Instant::now() + READY;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        let Ok(Into::Said(said)) = said.recv_timeout(left) else {
            return None;
        };
        match plan_said(who, &said) {
            Plan::Is(plan) => return plan,
            Plan::Ask(line) => talk.say(&line),
            Plan::Wait => {}
        }
    }
}

fn plan_lines(who: Who) -> Vec<Value> {
    match who {
        Who::Gemini => vec![],
        Who::Claude => claude::Claude::default().hello(),
        Who::ChatGpt => codex::plan_lines(),
        Who::Grok => grok::Grok::default().hello(),
    }
}

/// What one line comes to, for one who wants to know the plan.
#[derive(Debug, PartialEq)]
enum Plan {
    Is(Option<String>),
    Ask(Value),
    Wait,
}

fn plan_said(who: Who, said: &Value) -> Plan {
    let error = !said["error"].is_null();
    let id = said["id"].as_u64();
    let plan = match who {
        Who::Claude if said["type"] == "control_response" => {
            if said["response"]["subtype"] != "success" {
                return Plan::Is(None);
            }
            &said["response"]["response"]["account"]["subscriptionType"]
        }
        Who::ChatGpt if id == Some(2) && !error => &said["result"]["account"]["planType"],
        Who::Grok if id == Some(1) && !error => return Plan::Ask(grok::billing()),
        Who::Grok if id == Some(2) && !error => {
            let tier = &said["result"]["subscription_tier"];
            if tier.is_null() {
                return Plan::Is(None);
            }
            tier
        }
        // Nobody is signed in.
        Who::Grok if said["error"]["code"] == -32000 => &Value::Null,
        Who::ChatGpt | Who::Grok if error && id.is_some() => return Plan::Is(None),
        _ => return Plan::Wait,
    };
    let plan = plan.as_str().unwrap_or_default();
    let plan = plan.trim_start_matches("Claude ");
    let mut letters = plan.chars();
    Plan::Is(Some(match letters.next() {
        Some(first) if !["free", "unknown"].contains(&plan.to_lowercase().as_str()) => {
            first.to_uppercase().chain(letters).collect()
        }
        _ => String::new(),
    }))
}

fn command_in(program: &Path, folder: &Path) -> Command {
    let mut command = Command::new(program);
    command.current_dir(folder).stderr(Stdio::null());
    command
}

/// The process: its end is that of all it started.
struct Talk {
    process: Child,
    /// To the thread that writes: a program that does not read is not to hold up a stop.
    input: Sender<String>,
    _job: win::Job,
}

impl Talk {
    fn start(mut command: Command, tell: Sender<Into>) -> Option<Talk> {
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
        let (mut process, job) = win::Job::start(&mut command, CREATE_NO_WINDOW).ok()?;
        let (mut stdin, output) = (process.stdin.take()?, process.stdout.take()?);
        let (input, lines) = channel::<String>();
        let failed = tell.clone();
        std::thread::spawn(move || {
            for line in lines {
                let said = stdin.write_all(line.as_bytes());
                if said.and_then(|()| stdin.flush()).is_err() {
                    let _ = failed.send(Into::Closed);
                    return;
                }
            }
        });
        std::thread::spawn(move || {
            let mut output = BufReader::new(output);
            loop {
                let mut line = Vec::new();
                match output.by_ref().take(LONGEST).read_until(b'\n', &mut line) {
                    Ok(1..) => {}
                    _ => break,
                }
                // What is no JSON is for a person to read.
                if serde_json::from_slice(&line)
                    .is_ok_and(|said| tell.send(Into::Said(said)).is_err())
                {
                    return;
                }
            }
            let _ = tell.send(Into::Closed);
        });
        Some(Talk {
            process,
            input,
            _job: job,
        })
    }
}

/// Where what is said goes.
trait Say {
    fn say(&mut self, what: &Value);
}

impl Say for Talk {
    fn say(&mut self, what: &Value) {
        let _ = self.input.send(format!("{what}\n"));
    }
}

impl Drop for Talk {
    fn drop(&mut self) {
        let _ = self.process.kill();
    }
}

/// From the first order to the end of the program, which has `start` to be ready. Words are told a few times a second,
/// since each batch of a visible answer needs a new tree.
fn run<S: Say>(
    orders: &Receiver<Into>,
    wait: Duration,
    start: Duration,
    begin: impl FnOnce() -> Option<(S, Box<dyn Tongue>)>,
    mut tell: impl FnMut(Told) -> bool,
) {
    let mut asked = match orders.recv_timeout(wait) {
        Ok(Into::Ask(question, shot)) => Some((question, shot)),
        Err(RecvTimeoutError::Timeout) => None,
        _ => return,
    };
    let Some((mut talk, mut tongue)) = begin() else {
        tell(Told::Lost(Lost::Ended));
        return;
    };
    // A program that ended says so by what is heard of it next.
    for line in tongue.hello() {
        talk.say(&line);
    }
    let (mut ready, mut busy) = (false, false);
    let mut until = Instant::now() + start;
    let mut words = String::new();
    let mut last = Instant::now();
    loop {
        let now = Instant::now();
        let mut left = None;
        if !ready || busy {
            left = Some(until.saturating_duration_since(now));
        }
        if !words.is_empty() {
            let beat = (last + BEAT).saturating_duration_since(now);
            left = Some(left.map_or(beat, |left| left.min(beat)));
        }
        let order = match left {
            Some(left) => orders.recv_timeout(left),
            None => orders.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let mut told = Vec::new();
        match order {
            Ok(Into::Said(said)) => {
                // What it says before it is ready does not give it longer for that.
                if busy {
                    until = Instant::now() + SILENCE;
                }
                let mut heard = Heard::default();
                tongue.hear(&said, &mut heard);
                for line in &heard.say {
                    talk.say(line);
                }
                told = heard.told;
            }
            Ok(Into::Ask(question, shot)) => asked = Some((question, shot)),
            Ok(Into::Closed) => told.push(Told::Lost(Lost::Ended)),
            Ok(Into::End) | Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
        }
        for told in told {
            if let Told::Words(new) = told {
                words.push_str(&new);
                continue;
            }
            if !words.is_empty() && !tell(Told::Words(std::mem::take(&mut words))) {
                return;
            }
            match told {
                Told::Ready(_) => ready = true,
                Told::Done | Told::Cut => busy = false,
                _ => {}
            }
            let lost = matches!(told, Told::Lost(_));
            if !tell(told) || lost {
                return;
            }
        }
        if !words.is_empty() && last.elapsed() >= BEAT {
            last = Instant::now();
            if !tell(Told::Words(std::mem::take(&mut words))) {
                return;
            }
        }
        if (!ready || busy) && Instant::now() >= until {
            tell(Told::Lost(Lost::Silent));
            return;
        }
        if ready && !busy {
            if let Some((question, shot)) = asked.take() {
                busy = true;
                until = Instant::now() + SILENCE;
                let picture = shot.as_ref().map(|shot| shot.coded());
                talk.say(&tongue.ask(&plain(&question), picture));
            }
        }
    }
}

/// A question as nothing but a question. Two of the programs read a file that is named after an `@`, wherever that came from,
/// and take what begins with `/` for a command. A sign that is not seen keeps the two apart.
fn plain(question: &str) -> String {
    const APART: char = '\u{2060}';
    let mut out = String::with_capacity(question.len() + 8);
    if question.trim_start().starts_with('/') {
        out.push(APART);
    }
    let mut before = ' ';
    for c in question.chars() {
        out.push(c);
        // One in an address of a person stays as it is.
        if c == '@' && !before.is_ascii_alphanumeric() {
            out.push(APART);
        }
        before = c;
    }
    out
}

/// What a program says went wrong, in a sentence for a person.
fn wrong(words: &str) -> Lost {
    let small = words.to_lowercase();
    let has = |signs: &[&str]| signs.iter().any(|sign| small.contains(sign));
    if has(&[
        "log in",
        "login",
        "logged in",
        "sign in",
        "signed in",
        "authenticat",
        "unauthorized",
    ]) {
        return Lost::SignedOut;
    }
    if has(&[
        "usage limit",
        "rate limit",
        "hit your limit",
        "limit reached",
        "quota",
        "out of credits",
    ]) {
        return Lost::Spent;
    }
    /// Characters of it that are shown.
    const SHOWN: usize = 200;
    // Join with spaces before removing controls, but keep only what the panel shows.
    let mut chars = words
        .split_whitespace()
        .flat_map(|word| std::iter::once(' ').chain(word.chars()))
        .skip(1)
        .filter(|c| !c.is_control());
    let mut line: String = chars.by_ref().take(SHOWN).collect();
    if chars.next().is_some() {
        line.push('…');
    }
    Lost::Said(line)
}

/// The words of one answer, which a program may write in several goes with a search between them.
#[derive(Default)]
struct Words {
    any: bool,
    gap: bool,
}

impl Words {
    fn add(&mut self, words: &str, heard: &mut Heard) {
        if words.is_empty() {
            return;
        }
        let gap = if self.any && self.gap { "\n\n" } else { "" };
        heard.told.push(Told::Words(format!("{gap}{words}")));
        (self.any, self.gap) = (true, false);
    }

    fn pause(&mut self) {
        self.gap = true;
    }
}

#[cfg(test)]
mod tests;
