//! The person's own Claude Code, which is asked only when they press for it. It is told one text and nothing else, with every
//! tool, server and rule of theirs switched off.

use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use std::time::Duration;

use crate::win;

/// A page of text is there in half a minute.
const WAIT: Duration = Duration::from_secs(180);
/// Bytes of an answer.
const LONGEST: u64 = 1 << 20;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Claude Code as a terminal finds it, or where its installer puts it.
pub fn program() -> Option<PathBuf> {
    let under = |name: &str, rest: &str| Some(PathBuf::from(std::env::var_os(name)?).join(rest));
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .chain(under("USERPROFILE", r".local\bin"))
        .chain(under("APPDATA", "npm"))
        // Not one that depends on where this runs.
        .filter(|folder| folder.is_absolute())
        .flat_map(|folder| ["claude.exe", "claude.cmd"].map(|name| folder.join(name)))
        .find(|program| program.is_file())
}

/// What it says to `text`, which it is told is of the kind `manner` says. That is one line: the program may be a batch file, which
/// takes no more. On the thread that calls it, which waits. It works in `folder`, and finds nothing there.
pub fn say(program: &Path, folder: &Path, manner: &str, text: &str) -> Option<String> {
    let folder = folder.join("claude");
    std::fs::create_dir_all(&folder).ok()?;
    // In a file: quotes do not come through every way a program may be installed.
    let settings = folder.join("settings.json");
    std::fs::write(&settings, r#"{"disableAllHooks":true}"#).ok()?;
    let mut command = Command::new(program);
    command
        .current_dir(&folder)
        .args(["-p", "--no-session-persistence", "--output-format", "text"])
        .args(["--strict-mcp-config", "--setting-sources", ""])
        .args(["--tools", "", "--model", "sonnet", "--effort", "low"])
        .args(["--system-prompt", manner, "--settings"])
        .arg(settings)
        .env("DISABLE_AUTOUPDATER", "1")
        .env("CLAUDE_CODE_AUTO_CONNECT_IDE", "0")
        .env("CLAUDE_CODE_IDE_SKIP_AUTO_INSTALL", "1")
        .env("ENABLE_CLAUDEAI_MCP_SERVERS", "false")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);
    // The program's own sign-in is used, not a key or another service that stands in for it.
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
    let mut process = command.spawn().ok()?;
    let job = win::Job::around(&process);
    let (mut input, output) = (process.stdin.take()?, process.stdout.take()?);
    let text = text.to_string();
    std::thread::spawn(move || input.write_all(text.as_bytes()));
    let (tell, told) = channel();
    std::thread::spawn(move || {
        let mut said = String::new();
        let read = output.take(LONGEST).read_to_string(&mut said);
        let _ = tell.send(read.is_ok().then_some(said));
    });
    let said = told.recv_timeout(WAIT).ok().flatten();
    // With all it started.
    drop(job);
    let _ = process.kill();
    let _ = process.wait();
    said
}
