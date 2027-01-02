//! External source process runner: launches a user-installed program or script, passes arguments and environment, and
//! reads a single JSON reply from stdout.

use std::collections::HashSet;
use std::env;
use std::fs;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use lang::{tr, trf};
use serde_json::Value;

use super::manifest::{is_python_token, ActionKind, SourceSpec, PYTHON_FILE};
use super::{Fail, Found, Kind, List, Listed, Resolved, Why};
use crate::lock;
use crate::net;
use crate::tube::deck::Track;
use crate::win::Job;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
const CACHE: &str = "cache";
const NOTES: &str = "last-error.txt";
/// Maximum size of one audio file loaded into memory.
const MOST: usize = 64 << 20;
const PROBE: Duration = Duration::from_secs(8);
/// A search, list, or resolve request should not hang forever.
const QUICK: Duration = Duration::from_secs(75);
/// Fetching one track's audio can take longer.
const SLOW: Duration = Duration::from_secs(960);
/// Default timeout for setup/maintenance actions.
const ACTION: Duration = Duration::from_secs(600);

/// What the external source player asks for. Tests supply a fake implementation.
pub trait Backend: Send + Sync {
    fn source_name(&self) -> String;
    fn search(&self, query: &str, kind: Option<Kind>, limit: usize) -> Result<Found, Fail>;
    fn resolve(&self, query: &str) -> Result<Option<Resolved>, Fail>;
    fn list(&self, kind: Kind, id: &str) -> Result<Listed, Fail>;
    /// The track's audio bytes, fetched first when not cached.
    fn bytes(&self, id: &str) -> Result<Vec<u8>, Fail>;
    fn picture(&self, url: &str) -> Option<Vec<u8>>;
    /// Forget cached program lookup so the next call resolves it again.
    fn clear_cache(&self) {}
    /// Run a custom action declared in the source's manifest.
    fn action(&self, _action_id: &str) -> Result<String, String> {
        Err(tr!(
            "这个外部音源没有这个操作",
            "This external source doesn’t have that action"
        )
        .into())
    }
}

#[derive(Clone, Debug)]
struct Python {
    program: PathBuf,
    prefix: Vec<String>,
}

pub struct Runner {
    spec: SourceSpec,
    cache: PathBuf,
    notes: PathBuf,
    python: Mutex<Option<Python>>,
}

impl Runner {
    pub fn new(spec: SourceSpec) -> Runner {
        let cache = spec.dir.join(CACHE);
        let _ = fs::create_dir_all(&cache);
        let notes = spec.dir.join(NOTES);
        Runner {
            spec,
            cache,
            notes,
            python: Mutex::default(),
        }
    }

    fn note(&self, words: &str) {
        let _ = fs::write(&self.notes, words);
    }

    pub fn last_error(&self) -> String {
        let text = fs::read_to_string(&self.notes).unwrap_or_default();
        text.trim().chars().take(400).collect()
    }

    fn python(&self) -> Result<Python, Fail> {
        let mut held = lock(&self.python);
        if let Some(found) = &*held {
            return Ok(found.clone());
        }
        let mut all = self.manual_python();
        all.extend(python_candidates());
        let found = all.into_iter().find(probe_python);
        if let Some(found) = &found {
            *held = Some(found.clone());
        }
        found.ok_or_else(|| {
            Fail::of(
                Why::Missing,
                Some(
                    tr!(
                        "没找到 Python 3.10 以上的解释器，请在设置里填写 Python 路径",
                        "Couldn’t find Python 3.10 or newer. Set the Python path in Settings."
                    )
                    .into(),
                ),
            )
        })
    }

    fn manual_python(&self) -> Vec<Python> {
        let Ok(text) = fs::read_to_string(self.spec.dir.join(PYTHON_FILE)) else {
            return Vec::new();
        };
        let text = text.trim().trim_matches('"').trim();
        if text.is_empty() {
            return Vec::new();
        }
        let path = PathBuf::from(text);
        let mut all: Vec<Python> = Vec::new();
        let mut push = |program: PathBuf| {
            if !program.is_file() || all.iter().any(|py| py.program == program) {
                return;
            }
            let name = program
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            let prefix = if name == "py.exe" || name == "py" {
                vec!["-3".into()]
            } else {
                vec![]
            };
            all.push(Python { program, prefix });
        };
        if path.is_file() {
            push(path);
            return all;
        }
        if path.is_dir() {
            for candidate in [
                path.join("python.exe"),
                path.join("py.exe"),
                path.join("Scripts").join("python.exe"),
                path.join("bin").join("python"),
                path.join(".venv").join("Scripts").join("python.exe"),
                path.join("venv").join("Scripts").join("python.exe"),
                path.join("env").join("Scripts").join("python.exe"),
            ] {
                push(candidate);
            }
            let is_scripts = path
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("Scripts"));
            if is_scripts {
                if let Some(parent) = path.parent() {
                    push(parent.join("python.exe"));
                    push(parent.join("py.exe"));
                }
            }
            if let Ok(children) = fs::read_dir(&path) {
                let mut children: Vec<PathBuf> = children
                    .flatten()
                    .map(|entry| entry.path())
                    .filter(|child| child.is_dir())
                    .collect();
                children.sort();
                for child in children {
                    push(child.join("python.exe"));
                    push(child.join("py.exe"));
                    push(child.join("Scripts").join("python.exe"));
                }
            }
        }
        all
    }

    fn resolve_program(&self, tokens: &[String]) -> Result<(PathBuf, Vec<String>), Fail> {
        let Some((first, rest)) = tokens.split_first() else {
            return Err(Fail::plain(Why::Missing));
        };
        let (program, mut args) = if is_python_token(first) {
            let py = self.python()?;
            (py.program, py.prefix)
        } else {
            let expanded = self.spec.expand(first);
            let candidate = PathBuf::from(&expanded);
            let program = if candidate.is_absolute() {
                candidate
            } else {
                let local = self.spec.dir.join(&candidate);
                if local.is_file() {
                    local
                } else {
                    candidate
                }
            };
            (program, Vec::new())
        };
        for raw in rest {
            let expanded = self.spec.expand(raw);
            let local = self.spec.dir.join(&expanded);
            if !Path::new(&expanded).is_absolute() && local.is_file() {
                args.push(local.to_string_lossy().into_owned());
            } else {
                args.push(expanded);
            }
        }
        Ok((program, args))
    }

    fn apply_env(&self, command: &mut Command) {
        command
            .current_dir(&self.spec.dir)
            .env("FT_SOURCE_ID", &self.spec.id)
            .env("FT_SOURCE_DIR", &self.spec.dir)
            .env("FT_DATA_DIR", &self.spec.data_dir)
            .env("PYTHONIOENCODING", "utf-8")
            .env("PYTHONUTF8", "1");
        for (key, value) in &self.spec.env {
            let expanded = self.spec.expand(value);
            if key.eq_ignore_ascii_case("PYTHONPATH") {
                let existing = env::var_os("PYTHONPATH");
                let joined = match existing {
                    Some(more) if !more.is_empty() => env::join_paths(
                        std::iter::once(PathBuf::from(&expanded)).chain(env::split_paths(&more)),
                    )
                    .unwrap_or_else(|_| expanded.as_str().into()),
                    _ => expanded.as_str().into(),
                };
                command.env("PYTHONPATH", joined);
            } else {
                command.env(key, expanded);
            }
        }
    }

    fn call(
        &self,
        mode: &str,
        opts: &[(&str, &str)],
        root: &Path,
        limit: Duration,
    ) -> Result<Value, Fail> {
        let (program, base_args) = self.resolve_program(&self.spec.command)?;
        let mut command = Command::new(&program);
        command.args(&base_args).arg(mode);
        for (key, value) in opts {
            command.arg(format!("--{key}")).arg(value);
        }
        command.arg("--root").arg(root);
        self.apply_env(&mut command);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW);
        let (success, out, err, late) = bounded(command, limit).ok_or_else(|| {
            Fail::of(
                Why::Missing,
                Some(
                    tr!(
                        "无法启动外部音源程序，请检查配置",
                        "Couldn’t start the external source program. Check its configuration."
                    )
                    .into(),
                ),
            )
        })?;
        if late {
            self.note(&format!("{mode} did not finish in time"));
            return Err(Fail::plain(Why::Silent));
        }
        let stdout = String::from_utf8_lossy(&out);
        let stderr = String::from_utf8_lossy(&err);
        let reply: Value = match serde_json::from_str(stdout.trim()) {
            Ok(reply) => reply,
            Err(_) => {
                self.note(&format!(
                    "{mode} failed (ok={success})\nstdout: {}\nstderr: {}",
                    stdout.trim(),
                    stderr.trim()
                ));
                return Err(Fail::plain(Why::Refused));
            }
        };
        if reply["ok"] == true {
            return Ok(reply["data"].clone());
        }
        let message = reply["message"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
        if let Some(msg) = &message {
            self.note(msg);
        }
        let why = match reply["code"].as_str().unwrap_or_default() {
            "login" => Why::Login,
            "offline" => Why::Offline,
            "notfound" => Why::Gone,
            "missing" => Why::Missing,
            _ => Why::Refused,
        };
        Err(Fail::of(why, message))
    }

    fn cached(&self, id: &str) -> Option<PathBuf> {
        let usable = |path: &Path| {
            path.is_file()
                && path
                    .metadata()
                    .is_ok_and(|m| m.len() > 0 && m.len() as usize <= MOST)
        };
        let exact = self.cache.join(format!("{id}.m4a"));
        if usable(&exact) {
            return Some(exact);
        }
        let all = fs::read_dir(&self.cache).ok()?;
        all.flatten().map(|entry| entry.path()).find(|path| {
            let stem = path.file_stem().and_then(|s| s.to_str());
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            stem == Some(id)
                && matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "m4a" | "mp3" | "ogg" | "opus" | "flac" | "wav" | "aac"
                )
                && usable(path)
        })
    }

    fn run_terminal(&self, tokens: &[String]) -> Result<String, String> {
        let (program, args) = self
            .resolve_program(tokens)
            .map_err(|fail| fail.text().to_string())?;
        let mut cmdline = quote_cmd(&program.to_string_lossy());
        for arg in args {
            cmdline.push(' ');
            cmdline.push_str(&quote_cmd(&arg));
        }
        let mut command = Command::new("cmd.exe");
        command.raw_arg(format!("/K \"{cmdline}\""));
        self.apply_env(&mut command);
        command.creation_flags(CREATE_NEW_CONSOLE);
        command.spawn().map_err(|error| {
            trf!(
                "打不开命令行窗口：{error}",
                "Couldn’t open the terminal window: {error}"
            )
        })?;
        Ok(tr!(
            "已打开命令行窗口，完成后关闭窗口即可",
            "Opened a terminal window. Close it when finished."
        )
        .into())
    }
}

fn quote_cmd(arg: &str) -> String {
    if arg.is_empty()
        || arg
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '"' | '&' | '|' | '<' | '>' | '^'))
    {
        format!("\"{}\"", arg.replace('"', "\\\""))
    } else {
        arg.to_string()
    }
}

impl Backend for Runner {
    fn source_name(&self) -> String {
        self.spec.display_name().to_string()
    }

    fn search(&self, query: &str, kind: Option<Kind>, limit: usize) -> Result<Found, Fail> {
        let limit_text = limit.to_string();
        let mut opts = vec![("query", query), ("limit", limit_text.as_str())];
        if let Some(kind) = kind {
            opts.push(("kind", kind.as_str()));
        }
        let data = self.call("search", &opts, &self.spec.dir, QUICK)?;
        parse_found(&data)
    }

    fn resolve(&self, query: &str) -> Result<Option<Resolved>, Fail> {
        let data = self.call("resolve", &[("query", query)], &self.spec.dir, QUICK)?;
        Ok(parse_resolved(&data))
    }

    fn list(&self, kind: Kind, id: &str) -> Result<Listed, Fail> {
        let data = self.call(
            "list",
            &[("kind", kind.as_str()), ("id", id)],
            &self.spec.dir,
            QUICK,
        )?;
        parse_listed(&data)
    }

    fn bytes(&self, id: &str) -> Result<Vec<u8>, Fail> {
        if let Some(path) = self.cached(id) {
            match fs::read(&path) {
                Ok(bytes) if !bytes.is_empty() && bytes.len() <= MOST => return Ok(bytes),
                _ => {
                    let _ = fs::remove_file(&path);
                }
            }
        }
        let data = self.call("audio", &[("id", id)], &self.cache, SLOW)?;
        let path = data["path"]
            .as_str()
            .map(PathBuf::from)
            .filter(|path| path.is_file())
            .or_else(|| self.cached(id))
            .ok_or_else(|| Fail::plain(Why::Unplayable))?;
        let bytes = fs::read(path).map_err(|_| Fail::plain(Why::Unplayable))?;
        (!bytes.is_empty() && bytes.len() <= MOST)
            .then_some(bytes)
            .ok_or_else(|| Fail::plain(Why::Unplayable))
    }

    fn picture(&self, url: &str) -> Option<Vec<u8>> {
        if url.starts_with("https://") {
            let (status, bytes) = net::fetch(url, 8 << 20, &mut |_| ())?;
            return (status == 200).then_some(bytes);
        }
        // Local cover image within the external source's folder.
        let path = PathBuf::from(url);
        if path.is_file() {
            let canon_dir = fs::canonicalize(&self.spec.dir).ok()?;
            let canon_file = fs::canonicalize(&path).ok()?;
            if canon_file.starts_with(&canon_dir) && canon_file.metadata().ok()?.len() <= (8 << 20)
            {
                return fs::read(canon_file).ok();
            }
        }
        None
    }

    fn clear_cache(&self) {
        *lock(&self.python) = None;
        let _ = fs::remove_file(&self.notes);
    }

    fn action(&self, action_id: &str) -> Result<String, String> {
        let Some(action) = self.spec.actions.iter().find(|a| a.id == action_id) else {
            return Err(tr!(
                "这个外部音源没有这个操作",
                "This external source doesn’t have that action"
            )
            .into());
        };
        match &action.kind {
            ActionKind::Terminal(tokens) => self.run_terminal(tokens),
            ActionKind::Mode(mode) => {
                let limit = action
                    .timeout_secs
                    .map(Duration::from_secs)
                    .unwrap_or(ACTION);
                match self.call(mode, &[], &self.spec.dir, limit) {
                    Ok(data) => Ok(data["message"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| tr!("已完成", "Done"))
                        .into()),
                    Err(fail) => {
                        let detail = fail.message.filter(|s| !s.is_empty()).unwrap_or_else(|| {
                            let last = self.last_error();
                            if last.is_empty() {
                                fail.why.text().to_string()
                            } else {
                                last
                            }
                        });
                        Err(detail)
                    }
                }
            }
        }
    }
}

fn python_candidates() -> Vec<Python> {
    let mut all: Vec<Python> = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut push = |program: PathBuf, prefix: Vec<String>| {
        let lowered = program.to_string_lossy().to_ascii_lowercase();
        if lowered.contains(r"\windowsapps\") {
            return;
        }
        if seen.insert(program.clone()) {
            all.push(Python { program, prefix });
        }
    };
    let user = env::var_os("USERPROFILE").map(PathBuf::from);
    let local = env::var_os("LOCALAPPDATA").map(PathBuf::from);
    if let Some(local) = &local {
        push(local.join(r"Microsoft\WinGet\Links\python.exe"), vec![]);
        if let Ok(dirs) = fs::read_dir(local.join(r"Programs\Python")) {
            for dir in dirs.flatten() {
                push(dir.path().join("python.exe"), vec![]);
            }
        }
    }
    if let Some(user) = &user {
        push(user.join(r"scoop\shims\python.exe"), vec![]);
    }
    let path = env::var_os("PATH").unwrap_or_default();
    for dir in env::split_paths(&path) {
        push(dir.join("python.exe"), vec![]);
        push(dir.join("python3.exe"), vec![]);
        push(dir.join("python"), vec![]);
        push(dir.join("py.exe"), vec!["-3".into()]);
    }
    if let Some(windows) = env::var_os("SystemRoot") {
        push(PathBuf::from(windows).join(r"py.exe"), vec!["-3".into()]);
    }
    all
}

fn bounded(mut command: Command, limit: Duration) -> Option<(bool, Vec<u8>, Vec<u8>, bool)> {
    let mut child = command.spawn().ok()?;
    let Ok(job) = Job::around(&child) else {
        let _ = (child.kill(), child.wait());
        return None;
    };
    let mut stdout = child.stdout.take()?;
    let mut stderr = child.stderr.take()?;
    let out = thread::spawn(move || {
        let mut all = Vec::new();
        let _ = stdout.read_to_end(&mut all);
        all
    });
    let err = thread::spawn(move || {
        let mut all = Vec::new();
        let _ = stderr.read_to_end(&mut all);
        all
    });
    let deadline = Instant::now() + limit;
    let (success, late) = loop {
        match child.try_wait() {
            Ok(Some(status)) => break (status.success(), false),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break (false, true);
            }
        }
    };
    // Terminate any lingering grandchildren so inherited pipes close before joining.
    drop(job);
    let out = out.join().unwrap_or_default();
    let err = err.join().unwrap_or_default();
    Some((success, out, err, late))
}

fn probe_python(python: &Python) -> bool {
    if !python.program.is_file() {
        return false;
    }
    let mut command = Command::new(&python.program);
    command
        .args(&python.prefix)
        .args([
            "-c",
            "import sys; raise SystemExit(0 if sys.version_info >= (3, 10) else 1)",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);
    let Ok(mut child) = command.spawn() else {
        return false;
    };
    let Ok(_job) = Job::around(&child) else {
        let _ = (child.kill(), child.wait());
        return false;
    };
    let deadline = Instant::now() + PROBE;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

pub(crate) fn parse_found(data: &Value) -> Result<Found, Fail> {
    let tracks = data["tracks"]
        .as_array()
        .map(|all| all.iter().filter_map(parse_track).collect())
        .unwrap_or_default();
    let lists = |key: &str, kind: Kind| -> Vec<List> {
        data[key]
            .as_array()
            .map(|all| all.iter().filter_map(|raw| list_of(raw, kind)).collect())
            .unwrap_or_default()
    };
    Ok(Found {
        tracks,
        albums: lists("albums", Kind::Album),
        artists: lists("artists", Kind::Artist),
        playlists: lists("playlists", Kind::Playlist),
    })
}

pub(crate) fn parse_resolved(data: &Value) -> Option<Resolved> {
    if data.is_null() {
        return None;
    }
    let kind = data["kind"].as_str()?;
    match kind {
        "track" => parse_track(&data["track"]).map(Resolved::Track),
        "album" => list_of(&data["list"], Kind::Album).map(Resolved::List),
        "artist" => list_of(&data["list"], Kind::Artist).map(Resolved::List),
        "playlist" => list_of(&data["list"], Kind::Playlist).map(Resolved::List),
        _ => None,
    }
}

fn list_of(raw: &Value, kind: Kind) -> Option<List> {
    let id = raw["id"].as_str().filter(|id| !id.is_empty())?;
    Some(List {
        kind,
        id: id.into(),
        title: raw["title"].as_str().unwrap_or_default().into(),
        subtitle: raw["subtitle"].as_str().unwrap_or_default().into(),
        image: raw["image"].as_str().map(String::from),
    })
}

pub(crate) fn parse_track(raw: &Value) -> Option<Track> {
    let id = raw["id"].as_str().filter(|id| !id.is_empty())?;
    Some(Track {
        id: id.into(),
        title: raw["title"].as_str().unwrap_or_default().into(),
        artist: raw["artist"].as_str().unwrap_or_default().into(),
        album: raw["album"].as_str().unwrap_or_default().into(),
        length: raw["length"].as_f64(),
        image: raw["image"].as_str().map(String::from),
        ..Track::default()
    })
}

pub(crate) fn parse_listed(data: &Value) -> Result<Listed, Fail> {
    let tracks = data["tracks"]
        .as_array()
        .map(|all| all.iter().filter_map(parse_track).collect())
        .unwrap_or_default();
    Ok(Listed {
        title: data["title"].as_str().unwrap_or_default().into(),
        subtitle: data["subtitle"].as_str().unwrap_or_default().into(),
        image: data["image"].as_str().map(String::from),
        tracks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Folder;
    use serde_json::json;

    #[test]
    fn parses_found_listed_and_resolved() {
        let data = json!({
            "tracks": [{
                "id": "t1", "title": "晴天", "artist": "周杰伦", "album": "叶惠美",
                "length": 269.0, "image": "https://example.com/1.jpg"
            }],
            "albums": [{"id": "al", "title": "叶惠美", "subtitle": "周杰伦", "image": null}],
            "artists": [{"id": "ar", "title": "周杰伦", "subtitle": "艺术家"}],
            "playlists": []
        });
        let found = parse_found(&data).unwrap();
        assert_eq!(found.tracks.len(), 1);
        assert_eq!(found.tracks[0].id, "t1");
        assert_eq!(found.albums[0].kind, Kind::Album);
        assert_eq!(found.artists[0].kind, Kind::Artist);
        assert!(found.playlists.is_empty());

        let listed = parse_listed(&json!({
            "title": "歌单", "subtitle": "2 首", "image": null,
            "tracks": [{"id": "x", "title": "一"}, {"id": "", "title": "坏"}]
        }))
        .unwrap();
        assert_eq!((listed.title.as_str(), listed.tracks.len()), ("歌单", 1));
        assert!(parse_resolved(&Value::Null).is_none());
        let resolved = parse_resolved(&json!({
            "kind": "track",
            "track": {"id": "t9", "title": "夜曲"}
        }));
        assert!(matches!(resolved, Some(Resolved::Track(t)) if t.id == "t9"));
    }

    #[test]
    fn cached_matches_exact_file_stem_only() {
        let root = Folder::new();
        let dir = root.0.join("sources").join("local");
        fs::create_dir_all(&dir).unwrap();
        let spec = SourceSpec {
            id: "local".into(),
            dir,
            data_dir: root.0.clone(),
            name: "Local".into(),
            en: None,
            detail: None,
            detail_en: None,
            command: vec!["provider.exe".into()],
            env: Default::default(),
            python: false,
            actions: vec![],
        };
        let runner = Runner::new(spec);
        fs::write(runner.cache.join("song.live.mp3"), b"live").unwrap();
        assert_eq!(runner.cached("song"), None);
        assert_eq!(
            runner.cached("song.live"),
            Some(runner.cache.join("song.live.mp3"))
        );
        fs::write(runner.cache.join("song.mp3"), b"studio").unwrap();
        assert_eq!(runner.cached("song"), Some(runner.cache.join("song.mp3")));
    }

    #[test]
    fn manual_folder_finds_python_inside_venv() {
        let root = Folder::new();
        let dir = root.0.join("sources").join("local");
        let venv = root.0.join("venv");
        fs::create_dir_all(venv.join("Scripts")).unwrap();
        fs::write(venv.join("Scripts").join("python.exe"), b"x").unwrap();
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(PYTHON_FILE), venv.to_string_lossy().as_bytes()).unwrap();
        let spec = SourceSpec {
            id: "local".into(),
            dir,
            data_dir: root.0.clone(),
            name: "Local".into(),
            en: None,
            detail: None,
            detail_en: None,
            command: vec!["python".into(), "bridge.py".into()],
            env: Default::default(),
            python: true,
            actions: vec![],
        };
        let runner = Runner::new(spec);
        let found = runner.manual_python();
        assert!(found
            .iter()
            .any(|py| py.program == venv.join("Scripts").join("python.exe")));
    }
}
