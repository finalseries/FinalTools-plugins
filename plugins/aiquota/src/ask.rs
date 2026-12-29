//! Asks a service's own command-line program what is left. The program is signed in, not this plug-in, which reads none of
//! what it keeps and sends no prompt: each has a way to be asked for the numbers alone. An account the person added is the
//! same program with another folder for its own, where it signed in itself.
//!
//! | | |
//! | --- | --- |
//! | Claude Code | `get_usage` over the JSON lines it speaks with a program that runs it, marked experimental |
//! | Codex | `account/rateLimits/read` and `account/read` of `codex app-server`; `account/rateLimitResetCredit/consume` uses a card, `account/login/start` signs in |
//! | Grok CLI | `_x.ai/billing` of `grok agent stdio`, written down nowhere |
//! | Antigravity CLI | `agy usage --json`, `agy login --status` for the address, `agy login` in a window of its own |
//!
//! OpenCode's program does not tell. Its service does, at the address it gives for that, for the key of the plan. Gemini's app
//! is another plan than Antigravity's and has no program: its own page is asked as that page asks, as who signed in to it in
//! this plug-in's browser ([`google`]). Nothing says that it may be asked so, and Google may change it any day.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

use crate::google::{self, Found, Missed, Show, Site};
use crate::kept::{Pending, Store};
use crate::net;
use crate::service::{Account, Card, Failure, Limit, Service, WEEK};
use crate::win::{self, Console, Job};

/// How long a program has for all of its answer. Antigravity's unpacks itself each time.
const PATIENCE: Duration = Duration::from_secs(45);
/// How long it has to end by itself after that.
const GRACE: Duration = Duration::from_secs(2);
/// Bytes of one line it says, or of all of it.
const LONGEST: u64 = 8 << 20;

/// How long the person has to sign in.
const SIGNING: Duration = Duration::from_secs(15 * 60);
/// Between two looks at whether it was given up.
const LOOK: Duration = Duration::from_millis(200);
/// Seconds after which T3 Code's count of cards is too old.
const OLD: u64 = 24 * 60 * 60;
/// Where OpenCode tells what is left of its Go plan.
const OPENCODE: &str = "https://opencode.ai/inference/go/v1/usage";

/// Where Gemini's page asks what is left, where it did not show how it asks itself. The first is the number it has for the
/// question.
const GEMINI: &str = "_/BardChatUi/graphql/schemas/GEMINI_WEB_GRAPHQL/executeQuery?query_signature=2%2F5lDNmBrHIZkSoin7wYb4bP%2FSTTnKMgWgTsrorauoKeg%3D&variables=%7B%22g1Request%22%3A%7B%22entrypoints%22%3A%5B%22GEMINI_USAGE_SETTINGS_UPGRADE_BANNER%22%5D%7D%2C%22workspaceRequest%22%3A%7B%22recommendationsForSurfaceRequests%22%3A%5B%5D%7D%2C%22includeUsageLimits%22%3Atrue%7D";
/// Where its browser keeps who signed in, in the folder of the account.
const WEB: &str = "web";
/// How long after its page was opened where nobody sees it that is not done again: it is a whole browser.
const RESTS: Duration = Duration::from_secs(10 * 60);

pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// What a program says about an account.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Said {
    pub limits: Vec<Limit>,
    /// None if it has none, or was not asked.
    pub mail: Option<String>,
    pub cards: Vec<Card>,
    /// Every card there is is among them, by its id: one that is not is gone.
    pub listed: bool,
}

/// What came of using a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Reset,
    /// The limits are full enough: it was not used.
    Nothing,
    NoCard,
    /// This very use was done before.
    Already,
    /// The program is signed in with another account by now. Nothing was asked.
    Elsewhere,
    /// It could not be asked.
    Unsent,
    /// It was asked and nothing definite came back.
    Unsure,
    /// The card is not there any more, used or over: nobody knows which. Nothing was asked now.
    Gone,
}

/// What the plug-in needs of the world around it.
pub trait Ask: Send + Sync {
    /// Where the program is.
    fn find(&self, service: Service) -> Option<PathBuf>;
    /// Asks it. Takes seconds. One that has to be asked for the address apart is only if `mail`.
    fn ask(&self, account: Account, program: &Path, mail: bool) -> Result<Said, Failure>;
    /// Uses a reset card. The same `card.key` never uses a second one.
    fn redeem(&self, account: Account, program: &Path, card: &Pending) -> Outcome;
    /// Lets the person sign in to an account of their own once more, until `stop`, which is set if they give it up there.
    fn sign_in(
        &self,
        account: Account,
        program: &Path,
        stop: &AtomicBool,
        show: Show,
    ) -> Result<(), Failure>;
    /// Keeps the key the person typed for an account, which it is asked with from now on.
    fn enter(&self, account: Account, key: &str) -> Result<(), Failure>;
    /// Opens an address in the person's browser.
    fn browse(&self, url: &str);
    /// In Unix seconds.
    fn now(&self) -> u64;
    /// The clock on the wall then: year, month, day, hour, minute.
    fn local(&self, unix: u64) -> Option<[u16; 5]>;
}

/// The programs of this computer.
pub struct Programs {
    /// The plug-in's own. They are run in its folder, so that none takes a project's settings for its own.
    store: Store,
    opencode: String,
    gemini: Site,
    /// When Gemini's page was opened where nobody sees it.
    looked: Mutex<BTreeMap<Account, Instant>>,
}

impl Programs {
    pub fn new(store: Store) -> Programs {
        Programs {
            store,
            opencode: OPENCODE.into(),
            gemini: Site::default(),
            looked: Mutex::default(),
        }
    }

    fn command(&self, account: Account, program: &Path) -> Command {
        let mut command = Command::new(program);
        command
            .current_dir(self.store.folder())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW);
        if account.added() {
            let own = self.store.of(account);
            match account.service {
                Service::ChatGpt => command.env("CODEX_HOME", own),
                // It keeps its sign-in under the person's folder, or in Windows' vault, of which there is one.
                _ => command
                    .env("USERPROFILE", &own)
                    .env("HOME", &own)
                    .env("AGY_CLI_FORCE_FILE_TOKEN_STORAGE", "1"),
            };
        }
        command
    }

    fn claude(&self, account: Account, program: &Path) -> Result<Said, Failure> {
        // In a file: quotes do not come through every way a program may be installed.
        let settings = self.store.folder().join("claude-settings.json");
        std::fs::write(&settings, r#"{"disableAllHooks":true}"#).map_err(|_| Failure::Unknown)?;
        let mut command = self.command(account, program);
        command
            .args(["-p", "--verbose", "--no-session-persistence"])
            .args(["--input-format", "stream-json"])
            .args(["--output-format", "stream-json"])
            // None of the person's servers, hooks and tools: nothing is to run but the question.
            .args(["--strict-mcp-config", "--setting-sources", ""])
            .args(["--tools", "", "--settings"])
            .arg(settings)
            .env("DISABLE_AUTOUPDATER", "1")
            .env("CLAUDE_CODE_AUTO_CONNECT_IDE", "0")
            .env("CLAUDE_CODE_IDE_SKIP_AUTO_INSTALL", "1")
            .env("ENABLE_CLAUDEAI_MCP_SERVERS", "false");
        // The plan is asked about, not a key or another service that stands in for it.
        for name in [
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_AUTH_TOKEN",
            "ANTHROPIC_BASE_URL",
            "CLAUDECODE",
            "CLAUDE_CODE_ENTRYPOINT",
            "CLAUDE_CODE_USE_BEDROCK",
            "CLAUDE_CODE_USE_FOUNDRY",
            "CLAUDE_CODE_USE_VERTEX",
        ] {
            command.env_remove(name);
        }
        let mut talk = Talk::start(command)?;
        let mut ask = |id: &str, request: Value| {
            talk.say(&json!({"type": "control_request", "request_id": id, "request": request}))?;
            talk.hear(|said| {
                let answer = &said["response"];
                (said["type"] == "control_response" && answer["request_id"] == id)
                    .then(|| answer.clone())
            })
        };
        let hello = ask("1", json!({"subtype": "initialize"}))?;
        let answer = ask("2", json!({"subtype": "get_usage", "skip_behaviors": true}))?;
        talk.end();
        let answer = &answer["response"];
        let mail = address(&hello["response"]["account"]["email"]);
        let cards = claude_cards(answer).or_else(|| counted(mail.as_deref()?, self.now()));
        Ok(Said {
            limits: claude(answer)?,
            mail,
            cards: cards.unwrap_or_default(),
            listed: false,
        })
    }

    fn app_server(&self, account: Account, program: &Path) -> Result<Talk, Failure> {
        let mut command = self.command(account, program);
        command.arg("app-server");
        let mut talk = Talk::start(command)?;
        let client = json!({"name": "finaltools-aiquota", "version": env!("CARGO_PKG_VERSION")});
        talk.call(json!({"id": 1, "method": "initialize", "params": {"clientInfo": client}}))?;
        talk.say(&json!({"method": "initialized"}))?;
        Ok(talk)
    }

    fn codex(&self, account: Account, program: &Path) -> Result<Said, Failure> {
        let mut talk = self.app_server(account, program)?;
        let answer = talk.call(json!({"id": 2, "method": "account/rateLimits/read"}))?;
        let mail = codex_mail(&mut talk)?;
        talk.end();
        let (cards, listed) = codex_cards(&answer);
        Ok(Said {
            limits: codex(&answer)?,
            mail,
            cards,
            listed,
        })
    }

    fn grok(&self, account: Account, program: &Path) -> Result<Said, Failure> {
        let mut command = self.command(account, program);
        command.args(["agent", "stdio"]);
        let mut talk = Talk::start(command)?;
        let params = json!({"protocolVersion": 1, "clientCapabilities": {}});
        talk.call(json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": params}))?;
        let billing = json!({"jsonrpc": "2.0", "id": 2, "method": "_x.ai/billing", "params": {}});
        let answer = talk.call(billing)?;
        talk.end();
        let limits = grok(&answer)?;
        Ok(Said {
            limits,
            ..Said::default()
        })
    }

    fn antigravity(&self, account: Account, program: &Path, mail: bool) -> Result<Said, Failure> {
        let mut command = self.command(account, program);
        command.args(["usage", "--json"]);
        let limits = antigravity(&whole(command)?)?;
        // Each start of it takes seconds, so not every time.
        let mail = mail.then(|| {
            let mut command = self.command(account, program);
            command.args(["login", "--status"]);
            let (said, _) = output(command).ok()?;
            signed_in_as(&String::from_utf8_lossy(&said))
        });
        Ok(Said {
            limits,
            mail: mail.flatten(),
            ..Said::default()
        })
    }

    fn opencode(&self, account: Account) -> Result<Said, Failure> {
        let key = self.store.key(account).ok_or(Failure::SignedOut)?;
        let (status, answer) = net::get(
            &self.opencode,
            &[("Authorization", &format!("Bearer {key}"))],
        )
        .ok_or(Failure::Silent)?;
        let limits = match status {
            200 => opencode(&serde_json::from_slice(&answer).map_err(|_| Failure::Unknown)?)?,
            // No such key, or one without the plan.
            401 | 403 => return Err(Failure::SignedOut),
            _ => return Err(Failure::Unknown),
        };
        Ok(Said {
            limits,
            ..Said::default()
        })
    }

    fn gemini(&self, account: Account) -> Result<Said, Failure> {
        let kept = self.store.key(account).ok_or(Failure::SignedOut)?;
        let kept: Found = serde_json::from_str(&kept).map_err(|_| Failure::SignedOut)?;
        let (limits, mail) = match self.ask_gemini(&kept) {
            Ok(limits) => (limits, kept.mail),
            // Its browser would have no answer either.
            Err(Failure::Silent) => return Err(Failure::Silent),
            Err(failure) => {
                if !self.may_look(account) {
                    return Err(failure);
                }
                let folder = self.store.of(account).join(WEB);
                let found = google::look(&self.gemini, &folder).map_err(|missed| match missed {
                    Missed::Nobody => Failure::SignedOut,
                    Missed::Late | Missed::Stopped => Failure::Silent,
                    Missed::NoWeb => Failure::Unknown,
                })?;
                let mail = found.mail.clone().or(kept.mail);
                let found = Found { mail, ..found };
                self.keep_gemini(account, &found)?;
                let limits = match &found.answer {
                    Some(answer) => gemini(answer)?,
                    None => self.ask_gemini(&found)?,
                };
                (limits, found.mail)
            }
        };
        Ok(Said {
            limits,
            mail: mail.and_then(|mail| address(&json!(mail))),
            ..Said::default()
        })
    }

    /// Asks as the page does, without it.
    fn ask_gemini(&self, kept: &Found) -> Result<Vec<Limit>, Failure> {
        let own = &self.gemini.own;
        // Who signed in is told to nobody else.
        let shown = kept.url.clone().filter(|url| url.starts_with(own));
        let url = shown.unwrap_or_else(|| format!("{own}{GEMINI}"));
        let cookies = kept
            .cookies
            .iter()
            .map(|(name, value)| format!("{name}={value}"));
        let cookies = cookies.collect::<Vec<_>>().join("; ");
        let referer = format!("{own}usage");
        let headers = [("Cookie", cookies.as_str()), ("Referer", &referer)];
        match net::get(&url, &headers).ok_or(Failure::Silent)? {
            (200, answer) => gemini(&answer),
            (429 | 500.., _) => Err(Failure::Silent),
            // The sign-in is too old for it, or it asks in another way by now.
            _ => Err(Failure::Unknown),
        }
    }

    /// Whether the page may be opened again, which it is then.
    fn may_look(&self, account: Account) -> bool {
        let mut looked = self.looked.lock().unwrap_or_else(PoisonError::into_inner);
        let may = looked.get(&account).is_none_or(|at| at.elapsed() > RESTS);
        if may {
            looked.insert(account, Instant::now());
        }
        may
    }

    fn keep_gemini(&self, account: Account, found: &Found) -> Result<(), Failure> {
        let found = serde_json::to_string(found).map_err(|_| Failure::Unknown)?;
        self.enter(account, &found)
    }

    fn sign_in_gemini(
        &self,
        account: Account,
        stop: &AtomicBool,
        show: Show,
    ) -> Result<(), Failure> {
        let folder = self.store.of(account).join(WEB);
        let found = google::sign_in(&self.gemini, &folder, stop, show);
        let found = found.map_err(|missed| match missed {
            Missed::Stopped => {
                stop.store(true, Ordering::Relaxed);
                Failure::Silent
            }
            Missed::NoWeb => Failure::Missing,
            Missed::Nobody | Missed::Late => Failure::SignedOut,
        })?;
        self.looked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&account);
        self.keep_gemini(account, &found)
    }

    /// Its program asks and answers in a window of its own, since it may want a code typed.
    fn sign_in_antigravity(
        &self,
        account: Account,
        program: &Path,
        stop: &AtomicBool,
    ) -> Result<(), Failure> {
        let folder = program.parent().ok_or(Failure::Unknown)?;
        let path = std::env::var_os("PATH").unwrap_or_default();
        let path = std::iter::once(folder.into()).chain(std::env::split_paths(&path));
        let path = std::env::join_paths(path).map_err(|_| Failure::Unknown)?;
        let system = std::env::var_os("SystemRoot").ok_or(Failure::Unknown)?;
        let mut command = self.command(account, &Path::new(&system).join(r"System32\cmd.exe"));
        // `start` gives it a window; the program is found by its name, so that no path has to be quoted for either `cmd`.
        // It outlives this plug-in, as would the browser it may have started.
        command
            .raw_arg(r#"/d /c start "Antigravity" /wait cmd /d /c agy login"#)
            .env("PATH", path)
            .stdin(Stdio::null())
            .stdout(Stdio::null());
        let mut process =
            win::outliving(&mut command, CREATE_NO_WINDOW).map_err(|_| Failure::Unknown)?;
        let Ok(console) = Console::around(&process) else {
            // One that could not be given up is not begun.
            let _ = process.kill();
            return Err(Failure::Unknown);
        };
        loop {
            if let Some(ended) = process.try_wait().map_err(|_| Failure::Unknown)? {
                // Whether it is signed in is asked next.
                return ended.success().then_some(()).ok_or(Failure::Unknown);
            }
            if stop.load(Ordering::Relaxed) {
                console.end();
                return Err(Failure::Silent);
            }
            std::thread::sleep(LOOK);
        }
    }

    fn sign_in_codex(
        &self,
        account: Account,
        program: &Path,
        stop: &AtomicBool,
    ) -> Result<(), Failure> {
        let mut talk = self.app_server(account, program)?;
        let start =
            json!({"id": 2, "method": "account/login/start", "params": {"type": "chatgpt"}});
        let started = talk.call(start)?;
        let url = started["authUrl"].as_str().ok_or(Failure::Unknown)?;
        self.browse(url);
        talk.until = Instant::now() + SIGNING;
        let done = talk.hear_until(Some(stop), |said| {
            (said["method"] == "account/login/completed").then(|| said["params"]["success"] == true)
        });
        talk.end();
        done?.then_some(()).ok_or(Failure::SignedOut)
    }
}

impl Ask for Programs {
    /// As a terminal finds it, or where its installer puts it: FinalTools may have started before that changed the path.
    fn find(&self, service: Service) -> Option<PathBuf> {
        let under =
            |name: &str, rest: &str| Some(PathBuf::from(std::env::var_os(name)?).join(rest));
        let own = match service {
            Service::Claude => under("USERPROFILE", r".local\bin"),
            Service::ChatGpt => under("LOCALAPPDATA", r"Programs\OpenAI\Codex\bin"),
            Service::Grok => under("USERPROFILE", r".grok\bin"),
            Service::Antigravity => under("LOCALAPPDATA", r"agy\bin"),
            Service::Gemini | Service::OpenCode => return None,
        };
        let path = std::env::var_os("PATH").unwrap_or_default();
        let folders = std::env::split_paths(&path)
            .chain(own)
            .chain(under("APPDATA", "npm"));
        let name = service.command();
        folders
            // Not one that depends on where this runs.
            .filter(|folder| folder.is_absolute())
            .flat_map(|folder| ["exe", "cmd"].map(|kind| folder.join(format!("{name}.{kind}"))))
            .find(|program| program.is_file())
    }

    fn ask(&self, account: Account, program: &Path, mail: bool) -> Result<Said, Failure> {
        match account.service {
            Service::Claude => self.claude(account, program),
            Service::ChatGpt => self.codex(account, program),
            Service::Grok => self.grok(account, program),
            Service::Gemini => self.gemini(account),
            Service::Antigravity => self.antigravity(account, program, mail),
            Service::OpenCode => self.opencode(account),
        }
    }

    fn redeem(&self, account: Account, program: &Path, card: &Pending) -> Outcome {
        if account.service != Service::ChatGpt {
            return Outcome::Unsent;
        }
        let Ok(mut talk) = self.app_server(account, program) else {
            return Outcome::Unsent;
        };
        match codex_mail(&mut talk) {
            Ok(Some(mail)) if mail == card.mail => {}
            Ok(Some(_)) => return Outcome::Elsewhere,
            // Nobody knows whose it would be.
            Ok(None) | Err(_) => return Outcome::Unsent,
        }
        let mut params = json!({"idempotencyKey": card.key});
        if let Some(id) = &card.card {
            params["creditId"] = json!(id);
        }
        let method = "account/rateLimitResetCredit/consume";
        let answer = talk.call(json!({"id": 3, "method": method, "params": params}));
        talk.end();
        let answer = answer.unwrap_or_default();
        match answer["outcome"].as_str() {
            Some("reset") => Outcome::Reset,
            Some("nothingToReset") => Outcome::Nothing,
            Some("noCredit") => Outcome::NoCard,
            Some("alreadyRedeemed") => Outcome::Already,
            _ => Outcome::Unsure,
        }
    }

    fn sign_in(
        &self,
        account: Account,
        program: &Path,
        stop: &AtomicBool,
        show: Show,
    ) -> Result<(), Failure> {
        std::fs::create_dir_all(self.store.of(account)).map_err(|_| Failure::Unknown)?;
        match account.service {
            Service::ChatGpt => self.sign_in_codex(account, program, stop),
            Service::Gemini => self.sign_in_gemini(account, stop, show),
            Service::Antigravity => self.sign_in_antigravity(account, program, stop),
            Service::Claude | Service::Grok | Service::OpenCode => Err(Failure::Unknown),
        }
    }

    fn enter(&self, account: Account, key: &str) -> Result<(), Failure> {
        let kept = self.store.put_key(account, key);
        kept.then_some(()).ok_or(Failure::Unknown)
    }

    fn browse(&self, url: &str) {
        win::browse(url);
    }

    fn now(&self) -> u64 {
        let since = SystemTime::now().duration_since(UNIX_EPOCH);
        since.map_or(0, |since| since.as_secs())
    }

    fn local(&self, unix: u64) -> Option<[u16; 5]> {
        win::local(unix)
    }
}

/// A program that is spoken with in lines of JSON. It ends with this, and so does all it started.
struct Talk {
    process: Child,
    input: Option<ChildStdin>,
    lines: Receiver<Value>,
    until: Instant,
    _job: Job,
}

/// Starts it in a job. Until it is in there it could start another that is not; it has no time to.
fn start(command: &mut Command) -> Result<(Child, Job), Failure> {
    let mut process = command.spawn().map_err(|_| Failure::Unknown)?;
    match Job::around(&process) {
        Ok(job) => Ok((process, job)),
        Err(_) => {
            let _ = process.kill();
            Err(Failure::Unknown)
        }
    }
}

impl Talk {
    fn start(mut command: Command) -> Result<Talk, Failure> {
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
        let (mut process, job) = start(&mut command)?;
        let input = process.stdin.take();
        let mut output = BufReader::new(process.stdout.take().ok_or(Failure::Unknown)?);
        let (tell, lines) = channel();
        std::thread::spawn(move || loop {
            let mut line = Vec::new();
            match output.by_ref().take(LONGEST).read_until(b'\n', &mut line) {
                Ok(1..) => {}
                _ => return,
            }
            // What is no JSON is for a person to read.
            if serde_json::from_slice(&line).is_ok_and(|said| tell.send(said).is_err()) {
                return;
            }
        });
        Ok(Talk {
            process,
            input,
            lines,
            until: Instant::now() + PATIENCE,
            _job: job,
        })
    }

    fn say(&mut self, what: &Value) -> Result<(), Failure> {
        let input = self.input.as_mut().ok_or(Failure::Unknown)?;
        let said = input.write_all(format!("{what}\n").as_bytes());
        said.and_then(|()| input.flush())
            .map_err(|_| Failure::Unknown)
    }

    /// The first thing it says that is picked; the rest is not for this plug-in.
    fn hear<T>(&mut self, pick: impl Fn(&Value) -> Option<T>) -> Result<T, Failure> {
        self.hear_until(None, pick)
    }

    fn hear_until<T>(
        &mut self,
        stop: Option<&AtomicBool>,
        pick: impl Fn(&Value) -> Option<T>,
    ) -> Result<T, Failure> {
        loop {
            let left = self.until.saturating_duration_since(Instant::now());
            // Before each, since it may never stop talking.
            if left.is_zero() || stop.is_some_and(|s| s.load(Ordering::Relaxed)) {
                return Err(Failure::Silent);
            }
            let wait = if stop.is_some() { left.min(LOOK) } else { left };
            match self.lines.recv_timeout(wait) {
                Ok(said) => {
                    if let Some(picked) = pick(&said) {
                        return Ok(picked);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(Failure::Unknown),
            }
        }
    }

    /// A request with a number, and the result it is answered with.
    fn call(&mut self, request: Value) -> Result<Value, Failure> {
        self.say(&request)?;
        let answer = self.hear(|said| {
            // A request of its own may have the same number.
            (said["id"] == request["id"] && said.get("method").is_none()).then(|| said.clone())
        })?;
        match answer.get("result") {
            Some(result) => Ok(result.clone()),
            None => Err(refused(&answer["error"])),
        }
    }

    /// It has said what it was asked: it ends by itself when nothing more can come, or a moment later without that.
    fn end(&mut self) {
        self.input = None;
        let by = Instant::now() + GRACE;
        while matches!(self.process.try_wait(), Ok(None)) && Instant::now() < by {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Whether an error says that nobody is signed in. Each program has its own words for it and no number.
fn refused(error: &Value) -> Failure {
    signed_out(error["message"].as_str().unwrap_or_default())
}

fn signed_out(words: &str) -> Failure {
    let words = words.to_lowercase();
    let signs = ["auth", "log in", "login", "sign in", "signed in"];
    if signs.iter().any(|sign| words.contains(sign)) {
        Failure::SignedOut
    } else {
        Failure::Unknown
    }
}

/// All a program says before it ends, and what it says went wrong.
fn output(mut command: Command) -> Result<(Vec<u8>, Vec<u8>), Failure> {
    command.stdin(Stdio::null());
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let (mut process, _job) = start(&mut command)?;
    let read = |from: Option<Box<dyn Read + Send>>| {
        let (tell, said) = channel();
        std::thread::spawn(move || {
            let mut all = Vec::new();
            let _ = from.map(|from| from.take(LONGEST).read_to_end(&mut all));
            let _ = tell.send(all);
        });
        said
    };
    let said = read(process.stdout.take().map(|o| Box::new(o) as _));
    let wrong = read(process.stderr.take().map(|o| Box::new(o) as _));
    let until = Instant::now() + PATIENCE;
    let wait = |from: Receiver<Vec<u8>>| {
        let left = until.saturating_duration_since(Instant::now());
        from.recv_timeout(left).map_err(|_| Failure::Silent)
    };
    Ok((wait(said)?, wait(wrong)?))
}

/// What it says is one JSON object, with a line for a person before it at most.
fn whole(command: Command) -> Result<Value, Failure> {
    let (said, wrong) = output(command)?;
    let from = said.iter().position(|b| *b == b'{');
    let from = from.ok_or_else(|| signed_out(&String::from_utf8_lossy(&wrong)))?;
    serde_json::from_slice(&said[from..]).map_err(|_| Failure::Unknown)
}

/// An address and nothing else: it is shown.
fn address(text: &Value) -> Option<String> {
    let text = text.as_str()?.trim();
    let plain = |c: char| !c.is_control() && !c.is_whitespace();
    let fits = text.contains('@') && text.len() <= 254 && text.chars().all(plain);
    fits.then(|| text.into())
}

/// `Signed in as somebody@example.com (Google OAuth).`
fn signed_in_as(said: &str) -> Option<String> {
    let (_, rest) = said.split_once("Signed in as ")?;
    address(&json!(rest.split_whitespace().next()?))
}

fn codex_mail(talk: &mut Talk) -> Result<Option<String>, Failure> {
    let read = json!({"id": "mail", "method": "account/read", "params": {"refreshToken": false}});
    Ok(address(&talk.call(read)?["account"]["email"]))
}

fn unix(when: &Value) -> Option<u64> {
    let when = OffsetDateTime::parse(when.as_str()?, &Rfc3339).ok()?;
    when.unix_timestamp().try_into().ok()
}

/// None of them is no answer that can be shown.
fn some(limits: Vec<Limit>) -> Result<Vec<Limit>, Failure> {
    if limits.is_empty() {
        return Err(Failure::Unknown);
    }
    Ok(limits)
}

fn claude(answer: &Value) -> Result<Vec<Limit>, Failure> {
    if answer["rate_limits_available"] != true {
        return Err(match answer.get("rate_limits_available") {
            Some(_) => Failure::SignedOut,
            None => Failure::Unknown,
        });
    }
    let limit = |(name, minutes)| {
        let limit = &answer["rate_limits"][name];
        let used = limit["utilization_precise"].as_f64();
        let used = used.or_else(|| limit["utilization"].as_f64())?;
        Some(Limit::new(minutes, 100.0 - used, unix(&limit["resets_at"])))
    };
    let limits = [("five_hour", 300), ("seven_day", 10_080)];
    some(limits.into_iter().filter_map(limit).collect())
}

fn opencode(answer: &Value) -> Result<Vec<Limit>, Failure> {
    let limit = |(name, minutes)| {
        let limit = &answer["usage"][name];
        let used = limit["percent"].as_f64()?;
        Some(Limit::new(minutes, 100.0 - used, unix(&limit["resetsAt"])))
    };
    let limits = [("rolling", 300), ("weekly", WEEK), ("monthly", 43_200)];
    some(limits.into_iter().filter_map(limit).collect())
}

/// Answers in a list, after a line that keeps other pages from reading it. One is about who looks.
fn gemini(answer: &[u8]) -> Result<Vec<Limit>, Failure> {
    let from = answer.iter().position(|b| *b == b'[');
    let answers = &answer[from.ok_or(Failure::Unknown)?..];
    let answers: Vec<Value> = serde_json::from_slice(answers).map_err(|_| Failure::Unknown)?;
    let viewers = answers.iter().filter_map(|a| a["data"].get("viewer"));
    let mut failure = Failure::Unknown;
    for viewer in viewers {
        let nobody = viewer["status"]["rejectionReason"] == "UNAUTHENTICATED";
        if viewer.is_null() || nobody {
            failure = Failure::SignedOut;
            continue;
        }
        let new = &viewer["if_can_see_usage_limits"]["rpcs"]["getUsageInfo"]["pools"];
        let old = &viewer["rpcs"]["getUsageInfo"]["pools"];
        let pools = new.as_array().or(old.as_array());
        let limit = |(name, minutes)| {
            let pool = pools?.iter().find(|p| p["poolType"] == name)?;
            let used = pool["percentageUsed"].as_f64()?;
            let resets = unix(&pool["gxu"]["windowRefreshesAt"]);
            Some(Limit::new(minutes, 100.0 - used * 100.0, resets))
        };
        let limits = [("GXU_FIVE_HOURLY", 300), ("GXU_WEEKLY", WEEK)];
        let limits: Vec<_> = limits.into_iter().filter_map(limit).collect();
        if !limits.is_empty() {
            return Ok(limits);
        }
    }
    Err(failure)
}

/// More than anybody has.
const MOST_CARDS: u64 = 99;

/// None if it says nothing about cards, which it does not say where there is none.
fn claude_cards(answer: &Value) -> Option<Vec<Card>> {
    let grants = answer["rate_limits"]["cedar_ember"]["grants"].as_array()?;
    let cards = grants.iter().filter(|g| g["paused"] != true);
    let cards = cards.flat_map(|grant| {
        let left = grant["resets_left"].as_u64().unwrap_or(0).min(MOST_CARDS);
        let expires = unix(&grant["ends_at"]);
        (0..left).map(move |_| Card { id: None, expires })
    });
    Some(cards.collect())
}

/// How many cards T3 Code last counted for the same person, from what it keeps for its own window. No sign-in is in it.
fn counted(mail: &str, now: u64) -> Option<Vec<Card>> {
    let home = PathBuf::from(std::env::var_os("USERPROFILE")?);
    let kept = std::fs::read(home.join(r".t3\caches\claudeAgent.json")).ok()?;
    counted_in(&serde_json::from_slice(&kept).ok()?, mail, now)
}

fn counted_in(kept: &Value, mail: &str, now: u64) -> Option<Vec<Card>> {
    let limits = &kept["usageLimits"];
    let cards = &limits["resetCredits"];
    let at = unix(&limits["checkedAt"])?;
    if kept["auth"]["email"] != mail || now.saturating_sub(at) > OLD {
        return None;
    }
    let count = cards["availableCount"].as_u64()?.min(MOST_CARDS);
    // It says when the first of them is over.
    let expires = |n| (n == 0).then(|| unix(&cards["nextExpiresAt"])).flatten();
    let card = |n| Card {
        id: None,
        expires: expires(n),
    };
    Some((0..count).map(card).collect())
}

/// The cards, and whether that is each there is by its id.
fn codex_cards(answer: &Value) -> (Vec<Card>, bool) {
    let cards = &answer["rateLimitResetCredits"];
    let told = cards["availableCount"].as_u64();
    let listed = cards["credits"].as_array().into_iter().flatten();
    let listed = listed.filter(|c| c["status"] == "available").map(|c| Card {
        id: c["id"].as_str().map(Into::into),
        expires: c["expiresAt"].as_u64(),
    });
    let mut all: Vec<_> = listed.take(MOST_CARDS as usize).collect();
    // It may say how many there are and not which.
    if cards["credits"].is_null() {
        all.resize(told.unwrap_or(0).min(MOST_CARDS) as usize, Card::default());
    }
    let few = all.len() < MOST_CARDS as usize;
    let each = told.is_none_or(|told| told == all.len() as u64);
    let listed = cards["credits"].is_array() && few && each && all.iter().all(|c| c.id.is_some());
    (all, listed)
}

fn codex(answer: &Value) -> Result<Vec<Limit>, Failure> {
    // Either may be the week: how long it goes over is what it says itself.
    let limit = |name| {
        let limit = &answer["rateLimits"][name];
        let minutes = limit["windowDurationMins"].as_u64()?.try_into().ok()?;
        let left = 100.0 - limit["usedPercent"].as_f64()?;
        Some(Limit::new(minutes, left, limit["resetsAt"].as_u64()))
    };
    some(
        ["primary", "secondary"]
            .into_iter()
            .filter_map(limit)
            .collect(),
    )
}

fn grok(answer: &Value) -> Result<Vec<Limit>, Failure> {
    let config = &answer["config"];
    let period = &config["currentPeriod"];
    let (start, end) = (unix(&period["start"]), unix(&period["end"]));
    let long = start
        .zip(end)
        .and_then(|(start, end)| end.checked_sub(start));
    let minutes = long.and_then(|long| u32::try_from(long / 60).ok());
    let minutes = minutes.ok_or(Failure::Unknown)?;
    // A number that is nothing is left out of what it says.
    let used = match &config["creditUsagePercent"] {
        Value::Null => 0.0,
        used => used.as_f64().ok_or(Failure::Unknown)?,
    };
    Ok(vec![Limit::new(minutes, 100.0 - used, end)])
}

fn antigravity(answer: &Value) -> Result<Vec<Limit>, Failure> {
    let list = |of: &Value, name: &str| of[name].as_array().cloned().unwrap_or_default();
    let groups = list(&answer["command"]["data"], "groups");
    let buckets = groups.iter().flat_map(|group| list(group, "buckets"));
    let limit = |bucket: Value| {
        let minutes = match bucket["id"].as_str()? {
            "gemini-5h" => 300,
            "gemini-weekly" => 10_080,
            _ => return None,
        };
        let left = bucket["remaining_fraction"].as_f64()? * 100.0;
        // One that was not touched yet starts anew at no time, which it writes as 1970.
        let resets = unix(&bucket["reset_time"]).filter(|at| *at > 0);
        Some(Limit::new(minutes, left, resets))
    };
    some(buckets.filter_map(limit).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    fn limit(minutes: u32, left: u8, resets: u64) -> Limit {
        Limit {
            minutes,
            left,
            resets: Some(resets),
        }
    }

    /// As the programs of 2026-12-25 said it, with other numbers.
    #[test]
    fn what_each_program_says_is_understood() {
        let week = json!({"utilization": 24, "utilization_precise": 24.5, "resets_at": "2026-12-30T18:00:00Z"});
        let said = json!({"rate_limits_available": true, "subscription_type": "max",
            "rate_limits": {"five_hour": null, "seven_day": week}});
        assert_eq!(claude(&said), Ok(vec![limit(10_080, 76, 1_798_653_600)]));
        let short = json!({"utilization": 60, "resets_at": "2026-12-25T20:00:00.5+08:00"});
        let said = json!({"rate_limits_available": true, "rate_limits": {"five_hour": short, "seven_day": week}});
        let both = vec![
            limit(300, 40, 1_798_200_000),
            limit(10_080, 76, 1_798_653_600),
        ];
        assert_eq!(claude(&said), Ok(both));

        let said = json!({"rateLimits": {"primary": {"usedPercent": 74, "windowDurationMins": 10_080, "resetsAt": 5},
            "secondary": null}});
        assert_eq!(codex(&said), Ok(vec![limit(10_080, 26, 5)]));

        let period = json!({"type": "USAGE_PERIOD_TYPE_WEEKLY", "start": "2026-12-20T00:00:00Z", "end": "2026-12-27T00:00:00Z"});
        let said = json!({"config": {"creditUsagePercent": 25.0, "currentPeriod": period}});
        assert_eq!(grok(&said), Ok(vec![limit(10_080, 75, 1_798_329_600)]));
        let said = json!({"config": {"currentPeriod": period}});
        assert_eq!(grok(&said), Ok(vec![limit(10_080, 100, 1_798_329_600)]));

        let bucket = |id, left| json!({"id": id, "remaining_fraction": left, "reset_time": "2026-12-27T00:00:00Z"});
        let said = json!({"command": {"data": {"groups": [
            {"buckets": [bucket("gemini-weekly", 0.891), bucket("gemini-5h", 1.0)]},
            {"buckets": [bucket("other-weekly", 0.1)]}]}}});
        let both = vec![
            limit(10_080, 89, 1_798_329_600),
            limit(300, 100, 1_798_329_600),
        ];
        assert_eq!(antigravity(&said), Ok(both));
    }

    #[test]
    fn cards_and_addresses_are_understood() {
        let card = |id: Option<&str>, expires| Card {
            id: id.map(Into::into),
            expires,
        };
        let credit =
            |id, status, expires: Value| json!({"id": id, "status": status, "expiresAt": expires});
        let listed = [
            credit("a", "available", json!(7)),
            credit("b", "redeemed", json!(8)),
            credit("c", "available", json!(null)),
        ];
        let said = json!({"rateLimitResetCredits": {"availableCount": 2, "credits": listed}});
        let both = [card(Some("a"), Some(7)), card(Some("c"), None)];
        assert_eq!(codex_cards(&said), (both.into(), true));
        let said = json!({"rateLimitResetCredits": {"availableCount": 2, "credits": null}});
        let two = vec![card(None, None), card(None, None)];
        assert_eq!(codex_cards(&said), (two, false));
        for none in [json!({}), json!({"rateLimitResetCredits": null})] {
            assert_eq!(codex_cards(&none), (vec![], false));
        }
        let said = json!({"rateLimitResetCredits": {"availableCount": 0, "credits": []}});
        assert_eq!(codex_cards(&said), (vec![], true));
        let one = json!([{"id": "a", "status": "available"}]);
        let said = json!({"rateLimitResetCredits": {"availableCount": 2, "credits": one}});
        assert_eq!(codex_cards(&said), (vec![card(Some("a"), None)], false));
        let said = json!({"rateLimitResetCredits": {"credits": [{"status": "available"}]}});
        assert_eq!(codex_cards(&said), (vec![card(None, None)], false));

        let grant = |left, paused| json!({"id": "g", "resets_left": left, "paused": paused, "ends_at": "2026-12-27T00:00:00Z"});
        let grants = json!([grant(2, false), grant(3, true), grant(0, false)]);
        let said = |ember: Value| json!({"rate_limits": {"cedar_ember": ember}});
        let soon = card(None, Some(1_798_329_600));
        let two = Some(vec![soon.clone(), soon.clone()]);
        assert_eq!(claude_cards(&said(json!({"grants": grants}))), two);
        assert_eq!(claude_cards(&said(json!(null))), None);

        let checked = "2026-12-26T00:00:00.123Z";
        let now = 1_798_329_600 - 80_000;
        let kept = json!({"auth": {"email": "a@example.com"}, "usageLimits": {"checkedAt": checked,
            "resetCredits": {"availableCount": 2, "nextExpiresAt": "2026-12-27T00:00:00Z"}}});
        let two = Some(vec![soon, card(None, None)]);
        assert_eq!(counted_in(&kept, "a@example.com", now), two);
        assert_eq!(counted_in(&kept, "b@example.com", now), None);
        assert_eq!(counted_in(&kept, "a@example.com", now + OLD), None);
        assert_eq!(counted_in(&json!({}), "a@example.com", now), None);

        let said = "Signed in as some.body@example.com (Google OAuth).\n";
        assert_eq!(signed_in_as(said).as_deref(), Some("some.body@example.com"));
        assert_eq!(signed_in_as("Error: not signed in"), None);
        for bad in [
            json!(null),
            json!("nobody"),
            json!("a@b\nc"),
            json!("a b@c"),
        ] {
            assert_eq!(address(&bad), None);
        }
        assert_eq!(signed_out("Error: not signed in; run"), Failure::SignedOut);
    }

    #[test]
    fn what_is_no_answer_is_told_apart() {
        let out =
            json!({"subscription_type": null, "rate_limits_available": false, "rate_limits": null});
        assert_eq!(claude(&out), Err(Failure::SignedOut));
        for read in [claude, codex, grok, antigravity] {
            for said in [
                json!({}),
                json!(null),
                json!([1]),
                json!({"config": 1, "rateLimits": "x"}),
            ] {
                assert_eq!(read(&said), Err(Failure::Unknown), "{said}");
            }
        }
        let error = |words: &str| refused(&json!({"code": -32600, "message": words}));
        let words = "codex account authentication required to read rate limits";
        assert_eq!(error(words), Failure::SignedOut);
        assert_eq!(error("Method not found"), Failure::Unknown);
        assert_eq!(refused(&Value::Null), Failure::Unknown);
    }

    /// Through a `.cmd`, as npm puts them there.
    fn write(folder: &Folder, name: &str, lines: &str) -> PathBuf {
        let path = folder.0.join(name);
        let lines = lines.trim().replace('\n', "\r\n");
        std::fs::write(&path, format!("@echo off\r\n{lines}\r\n")).unwrap();
        path
    }

    #[test]
    fn a_program_is_spoken_with_and_gone_after() {
        let folder = Folder::new();
        let programs = Programs::new(Store::new(folder.0.clone()));
        let said = r#"
echo Hello
echo {"id":2,"method":"ask"}
echo {"id":1,"result":{}}
echo {"id":2,"result":{"rateLimits":{"primary":{"usedPercent":40,"windowDurationMins":300}}}}
echo {"id":"mail","result":{"account":{"email":"a@example.com"}}}
set /p x="#;
        let codex = write(&folder, "codex.cmd", said);
        let said = programs
            .ask(Account::first(Service::ChatGpt), &codex, false)
            .unwrap();
        assert_eq!(said.limits, [Limit::new(300, 60.0, None)]);
        assert_eq!(said.mail.as_deref(), Some("a@example.com"));
        // One that ends, one that is not there, and one that says something else.
        let ends = write(&folder, "ends.cmd", "exit 1");
        let absent = folder.0.join("absent.exe");
        let services = crate::service::ALL.into_iter().filter(|s| !s.asked_here());
        for account in services.map(Account::first) {
            for program in [&ends, &absent] {
                let said = programs.ask(account, program, true);
                assert_eq!(said, Err(Failure::Unknown));
            }
        }
        let out = write(&folder, "out.cmd", "echo Error: not signed in 1>&2\nexit 1");
        let first = Account::first(Service::Antigravity);
        assert_eq!(programs.ask(first, &out, true), Err(Failure::SignedOut));
        // What it started goes with it.
        let mut command =
            programs.command(first, &write(&folder, "stays.cmd", "ping -n 60 127.0.0.1"));
        command.stdout(Stdio::piped());
        let (mut process, job) = start(&mut command).unwrap();
        let mut output = process.stdout.take().unwrap();
        let (report, receive) = channel();
        std::thread::spawn(move || {
            report.send(output.read_exact(&mut [0; 8])).unwrap();
            let _ = output.read_to_end(&mut Vec::new());
            let _ = report.send(Ok(()));
        });
        let limit = Duration::from_secs(20);
        receive.recv_timeout(limit).expect("ping started").unwrap();
        drop(job);
        receive
            .recv_timeout(limit)
            .expect("the ping is gone")
            .unwrap();
    }

    /// Stand-ins: no real card is ever used by a test.
    #[test]
    fn a_program_that_talks_without_end_is_given_up() {
        let folder = Folder::new();
        let line = r#"
:again
echo {"method":"more"}
goto again"#;
        let program = write(&folder, "talks.cmd", line);
        let mut talk = Talk::start(Command::new(program)).unwrap();
        talk.until = Instant::now() + Duration::from_millis(500);
        let by = Instant::now() + Duration::from_secs(20);
        let none = |_: &Value| None::<()>;
        assert_eq!(talk.hear(none), Err(Failure::Silent));
        talk.until = by;
        let stop = AtomicBool::new(true);
        assert_eq!(talk.hear_until(Some(&stop), none), Err(Failure::Silent));
        assert!(Instant::now() < by);
    }

    #[test]
    fn a_card_is_used_for_who_was_shown_and_what_is_not_definite_is_not_told_as_done() {
        let folder = Folder::new();
        let programs = Programs::new(Store::new(folder.0.clone()));
        let account = Account::first(Service::ChatGpt);
        let card = Pending {
            key: "the-key".into(),
            service: Service::ChatGpt,
            mail: "a@example.com".into(),
            card: Some("the-card".into()),
            expires: None,
        };
        let redeem = |last: &str| {
            let lines = format!(
                r#"
echo {{"id":1,"result":{{}}}}
echo {{"id":"mail","result":{{"account":{{"email":"a@example.com"}}}}}}
{last}
findstr "^" >"%~dp0heard.txt""#
            );
            programs.redeem(account, &write(&folder, "codex.cmd", &lines), &card)
        };
        let outcome = |said: &str| {
            redeem(&format!(
                r#"echo {{"id":3,"result":{{"outcome":"{said}"}}}}"#
            ))
        };
        assert_eq!(outcome("reset"), Outcome::Reset);
        let heard = std::fs::read_to_string(folder.0.join("heard.txt")).unwrap();
        for part in [r#""idempotencyKey":"the-key""#, r#""creditId":"the-card""#] {
            assert!(heard.contains(part), "{heard}");
        }
        assert_eq!(outcome("nothingToReset"), Outcome::Nothing);
        assert_eq!(outcome("noCredit"), Outcome::NoCard);
        assert_eq!(outcome("alreadyRedeemed"), Outcome::Already);
        assert_eq!(outcome("something new"), Outcome::Unsure);
        assert_eq!(
            redeem(r#"echo {"id":3,"error":{"message":"timed out"}}"#),
            Outcome::Unsure
        );
        assert_eq!(redeem("exit"), Outcome::Unsure);

        // Somebody else by now, and one that cannot be asked.
        let other = Pending {
            mail: "b@example.com".into(),
            ..card.clone()
        };
        let codex = folder.0.join("codex.cmd");
        write(
            &folder,
            "codex.cmd",
            r#"
echo {"id":1,"result":{}}
echo {"id":"mail","result":{"account":{"email":"a@example.com"}}}
set /p x="#,
        );
        assert_eq!(programs.redeem(account, &codex, &other), Outcome::Elsewhere);
        // Or nobody says who.
        let nobody = r#"
echo {"id":1,"result":{}}
echo {"id":"mail","result":{"account":null}}
echo {"id":3,"result":{"outcome":"reset"}}
set /p x="#;
        write(&folder, "codex.cmd", nobody);
        assert_eq!(programs.redeem(account, &codex, &card), Outcome::Unsent);
        write(&folder, "codex.cmd", "exit");
        assert_eq!(programs.redeem(account, &codex, &card), Outcome::Unsent);
    }

    /// A service that gives each question the next of these answers, and what it was asked.
    fn service(answers: Vec<String>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/usage", door.local_addr().unwrap());
        let serve = move |answer: String| {
            let (mut line, _) = door.accept().unwrap();
            let mut asked = String::new();
            let mut lines = BufReader::new(line.try_clone().unwrap());
            while !asked.ends_with("\r\n\r\n") {
                assert_ne!(lines.read_line(&mut asked).unwrap(), 0);
            }
            line.write_all(answer.as_bytes()).unwrap();
            asked
        };
        let asked = std::thread::spawn(move || answers.into_iter().map(serve).collect());
        (url, asked)
    }

    #[test]
    fn opencode_is_asked_itself_with_the_key_that_was_typed() {
        let folder = Folder::new();
        let store = Store::new(folder.0.clone());
        let mut programs = Programs::new(store.clone());
        let account = Account {
            service: Service::OpenCode,
            number: 2,
        };
        let ask = |programs: &Programs| programs.ask(account, Path::new(""), true);
        assert_eq!(ask(&programs), Err(Failure::SignedOut), "there is no key");

        let of = |percent: f64, resets: &str| json!({"status": "ok", "percent": percent, "resetsAt": resets});
        let usage = json!({"usage": {
            "rolling": of(12.0, "2026-12-25T15:00:00.000Z"),
            "weekly": of(40.5, "2026-12-28T00:00:00.000Z"),
            "monthly": of(71.0, "2027-01-09T00:00:00.000Z"),
        }});
        let reply = |status: &str, body: String| {
            let length = body.len();
            format!(
                "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
            )
        };
        let (url, asked) = service(vec![
            reply("200 OK", usage.to_string()),
            reply("401 Unauthorized", "{}".into()),
            reply("403 Forbidden", "{}".into()),
            reply("500 Oh", usage.to_string()),
            reply("200 OK", "<html>".into()),
            reply("200 OK", r#"{"usage":{}}"#.into()),
            // It leads elsewhere, where the key is not to go.
            reply("302 Found\r\nLocation: https://example.com/", String::new()),
        ]);
        programs.opencode = url;
        assert_eq!(programs.enter(account, "sk-the-key"), Ok(()));
        let said = ask(&programs).unwrap();
        let wanted = [
            limit(300, 88, 1_798_210_800),
            limit(WEEK, 60, 1_798_416_000),
            limit(43_200, 29, 1_799_452_800),
        ];
        assert_eq!((said.limits.as_slice(), said.mail), (&wanted[..], None));
        assert_eq!(ask(&programs), Err(Failure::SignedOut));
        assert_eq!(ask(&programs), Err(Failure::SignedOut));
        for _ in 0..4 {
            assert_eq!(ask(&programs), Err(Failure::Unknown));
        }
        for asked in asked.join().unwrap() {
            assert!(asked.starts_with("GET /usage HTTP/1.1\r\n"), "{asked}");
            assert!(asked.contains("Authorization: Bearer sk-the-key\r\n"));
        }
        // Nobody is there any more.
        assert_eq!(ask(&programs), Err(Failure::Silent));

        // It is not there to be read, and goes with the account.
        let own = store.of(account);
        for file in std::fs::read_dir(&own).unwrap() {
            let kept = std::fs::read(file.unwrap().path()).unwrap();
            assert!(!kept.windows(7).any(|w| w == b"the-key"));
        }
        assert!(store.forget(account) && store.key(account).is_none());
    }

    /// Neither of these has a page.
    fn show() -> Show<'static> {
        Show {
            dark: false,
            page: &|_| panic!("there is a page"),
        }
    }

    /// Gemini's page as it answers: the 5 hours and the week, or who is not signed in.
    #[test]
    fn gemini_says_what_is_left_of_two_limits() {
        let read = |answer: &str| gemini(answer.as_bytes());
        let pools = r#"{"pools":[
            {"poolType":"GXU_WEEKLY","percentageUsed":0.405,"gxu":{"windowRefreshesAt":"2026-12-28T00:00:00Z"}},
            {"poolType":"OTHER","percentageUsed":1},
            {"poolType":"GXU_FIVE_HOURLY","percentageUsed":0,"gxu":{}}]}"#;
        let wanted = [Limit::new(300, 100.0, None), limit(WEEK, 60, 1_798_416_000)];
        let new = format!(
            r#")]}}'
[{{"data":{{}}}},{{"data":{{"viewer":{{"if_can_see_usage_limits":{{"rpcs":{{"getUsageInfo":{pools}}}}}}}}}}}]"#
        );
        let old = format!(r#"[{{"data":{{"viewer":{{"rpcs":{{"getUsageInfo":{pools}}}}}}}}}]"#);
        for answer in [new, old] {
            assert_eq!(read(&answer).as_deref(), Ok(&wanted[..]), "{answer}");
        }
        for nobody in [
            r#"[{"data":{"viewer":null}}]"#,
            r#"[{"data":{"viewer":{"status":{"rejectionReason":"UNAUTHENTICATED"}}}}]"#,
        ] {
            assert_eq!(read(nobody), Err(Failure::SignedOut));
        }
        for other in [
            "",
            "<!doctype html>",
            "[]",
            r#"[{"data":{"viewer":{"if_can_see_usage_limits":null}}}]"#,
            r#"[{"data":{"viewer":{"rpcs":{"getUsageInfo":{"pools":[{"poolType":"GXU_WEEKLY"}]}}}}}]"#,
        ] {
            assert_eq!(read(other), Err(Failure::Unknown), "{other}");
        }
    }

    #[test]
    fn gemini_is_asked_as_its_page_asks_and_by_nobody_else() {
        let folder = Folder::new();
        let store = Store::new(folder.0.clone());
        let mut programs = Programs::new(store.clone());
        let account = Account {
            service: Service::Gemini,
            number: 2,
        };
        let ask = |programs: &Programs| programs.ask(account, Path::new(""), true);
        assert_eq!(ask(&programs), Err(Failure::SignedOut), "nobody signed in");
        let body = r#"[{"data":{"viewer":{"rpcs":{"getUsageInfo":{"pools":[{"poolType":"GXU_WEEKLY","percentageUsed":0.25}]}}}}}]"#;
        let reply = |status: &str| {
            let length = body.len();
            format!(
                "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
            )
        };
        let busy = reply("503 Busy");
        let answers = vec![reply("200 OK"), reply("200 OK"), busy, reply("404 No")];
        let (url, asked) = service(answers);
        programs.gemini.own = url.replace("usage", "");
        let keep = |url: Option<String>| {
            let found = Found {
                cookies: vec![("a".into(), "1".into()), ("b".into(), "2=".into())],
                mail: Some("a@example.com".into()),
                url,
                answer: None,
            };
            programs.keep_gemini(account, &found).unwrap();
        };
        // The way the page showed, and the one that is known where it showed none or it is not the page's.
        keep(Some(format!("{}executeQuery?q=1", programs.gemini.own)));
        let said = ask(&programs).unwrap();
        assert_eq!(said.limits, [Limit::new(WEEK, 75.0, None)]);
        assert_eq!(said.mail.as_deref(), Some("a@example.com"));
        keep(Some("https://example.com/executeQuery?q=1".into()));
        assert!(ask(&programs).is_ok());
        assert_eq!(ask(&programs), Err(Failure::Silent));
        // Its browser was opened a moment ago, so it is not again.
        assert!(programs.may_look(account) && !programs.may_look(account));
        assert_eq!(ask(&programs), Err(Failure::Unknown));
        let asked = asked.join().unwrap();
        assert!(asked[0].starts_with("GET /executeQuery?q=1 HTTP/1.1\r\n"));
        assert!(asked[1].starts_with(&format!("GET /{GEMINI} HTTP/1.1\r\n")));
        for asked in asked {
            assert!(asked.contains("Cookie: a=1; b=2=\r\n"), "{asked}");
        }
        let kept = std::fs::read(store.of(account).join("key.bin")).unwrap();
        assert!(!kept.windows(7).any(|w| w == b"example"));
    }

    /// Each in a folder of its own, and the first where the person has it.
    #[test]
    fn an_account_more_is_signed_in_by_its_program() {
        let folder = Folder::new();
        let store = Store::new(folder.0.clone());
        let programs = Programs::new(store.clone());
        let second = |service| Account { service, number: 2 };
        let env = |account| {
            let command = programs.command(account, Path::new("x"));
            let env = command
                .get_envs()
                .filter_map(|(k, v)| Some((k.to_owned(), v?.to_owned())));
            env.map(|(k, _)| k.into_string().unwrap())
                .collect::<Vec<_>>()
        };
        assert!(env(Account::first(Service::Antigravity)).is_empty());
        assert_eq!(env(second(Service::ChatGpt)), ["CODEX_HOME"]);

        let line = r#"echo %1 %USERPROFILE% %AGY_CLI_FORCE_FILE_TOKEN_STORAGE%.>"%~dp0heard.txt""#;
        let agy = write(&folder, "agy.cmd", line);
        let (account, stop) = (second(Service::Antigravity), AtomicBool::new(false));
        assert_eq!(programs.sign_in(account, &agy, &stop, show()), Ok(()));
        let heard = std::fs::read_to_string(folder.0.join("heard.txt")).unwrap();
        let own = store.of(account);
        assert_eq!(heard.trim(), format!("login {} 1.", own.display()));
        assert!(own.is_dir());

        // It is given up: what runs in the window ends, and lets go of its files.
        let held = folder.0.join("held.txt");
        let line = r#"ping -n 60 127.0.0.1 >"%~dp0held.txt""#;
        let agy = write(&folder, "agy.cmd", line);
        let began = Instant::now();
        std::thread::scope(|scope| {
            let signs = scope.spawn(|| programs.sign_in(account, &agy, &stop, show()));
            while std::fs::read(&held).is_ok_and(|said| said.is_empty()) || !held.exists() {
                assert!(began.elapsed() < Duration::from_secs(20));
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(std::fs::remove_file(&held).is_err());
            stop.store(true, Ordering::Relaxed);
            assert_eq!(signs.join().unwrap(), Err(Failure::Silent));
        });
        assert!(began.elapsed() < Duration::from_secs(30));
        std::fs::remove_file(&held).unwrap();
        stop.store(false, Ordering::Relaxed);

        // No address, so no browser.
        let lines = r#"
echo {"id":1,"result":{}}
echo {"id":2,"result":{"authUrl":""}}
"#;
        let done = r#"echo {"method":"account/login/completed","params":{"success":true}}"#;
        let codex = write(&folder, "codex.cmd", &format!("{lines}{done}\nset /p x="));
        let chatgpt = second(Service::ChatGpt);
        assert_eq!(programs.sign_in(chatgpt, &codex, &stop, show()), Ok(()));
        // It is given up.
        let codex = write(
            &folder,
            "codex.cmd",
            &format!("{lines}ping -n 60 127.0.0.1 >nul"),
        );
        stop.store(true, Ordering::Relaxed);
        let began = Instant::now();
        assert_eq!(
            programs.sign_in(chatgpt, &codex, &stop, show()),
            Err(Failure::Silent)
        );
        assert!(began.elapsed() < Duration::from_secs(20));
    }
}
