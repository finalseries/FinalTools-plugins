//! The ChatGPT sign-in of Codex on this computer, which is used where the person has no other. It is Codex's: it is read and
//! never written, and only what a request carries is taken from it. A refresh token is good for one use, so when the sign-in
//! runs out Codex itself is asked to renew it (`account/read` of `codex app-server`).

use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use windows::core::PCWSTR;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};

use crate::chatgpt::{self, Session};

/// Far more than a sign-in takes, and than a line Codex says.
const MOST: u64 = 1 << 20;
/// How long Codex has to start and to renew it.
const PATIENCE: Duration = Duration::from_secs(25);
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Codex on this computer. The default is that there is none.
#[derive(Clone, Default)]
pub struct Codex {
    /// Where it keeps what is its own.
    folder: Option<PathBuf>,
    renew: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl Codex {
    /// `own` is the plug-in's folder: Codex is started there, so that it takes no project's settings for its own.
    pub fn here(own: &Path) -> Codex {
        let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
        let folder = var("CODEX_HOME")
            .map(PathBuf::from)
            .or_else(|| Some(PathBuf::from(var("USERPROFILE")?).join(".codex")));
        let own = own.to_path_buf();
        let renew = move || {
            if ask_renewal(&own).is_none() {
                eprintln!("Codex did not renew its sign-in");
            }
        };
        Codex::of(folder.filter(|f| f.is_absolute()), renew)
    }

    pub fn of(folder: Option<PathBuf>, renew: impl Fn() + Send + Sync + 'static) -> Codex {
        Codex {
            folder,
            renew: Some(Arc::new(renew)),
        }
    }

    /// None when nobody is signed in there with ChatGPT, or when Codex keeps it in Windows' vault.
    pub fn read(&self) -> Option<Session> {
        let path = self.folder.as_ref()?.join("auth.json");
        let small = fs::metadata(&path).ok()?.len() <= MOST;
        chatgpt::of_codex(&small.then(|| fs::read(&path).ok()).flatten()?)
    }

    /// Lets Codex renew it. What came of it is read again.
    pub fn renew(&self) {
        if let Some(renew) = &self.renew {
            renew();
        }
    }
}

/// As a terminal finds it, or where its installer puts it: FinalTools may have started before that changed the path.
fn find() -> Option<PathBuf> {
    let under = |name: &str, rest: &str| Some(PathBuf::from(std::env::var_os(name)?).join(rest));
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .chain(under("LOCALAPPDATA", r"Programs\OpenAI\Codex\bin"))
        .chain(under("APPDATA", "npm"))
        // Not one that depends on where this runs.
        .filter(|folder| folder.is_absolute())
        .flat_map(|folder| ["codex.exe", "codex.cmd"].map(|name| folder.join(name)))
        .find(|program| program.is_file())
}

fn ask_renewal(folder: &Path) -> Option<()> {
    let until = Instant::now() + PATIENCE;
    let mut process = Command::new(find()?)
        .arg("app-server")
        .current_dir(folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .ok()?;
    // It may be a script that starts the program: all of them end with this.
    let Ok(_job) = job(&process) else {
        let _ = process.kill();
        return None;
    };
    let mut input = process.stdin.take()?;
    let lines = lines(process.stdout.take()?);
    let client = json!({"name": "finaltools-imagegen", "version": env!("CARGO_PKG_VERSION")});
    let hello = json!({"id": 1, "method": "initialize", "params": {"clientInfo": client}});
    writeln!(input, "{hello}").ok()?;
    heard(&lines, 1, until)?;
    let ask = json!({"id": 2, "method": "account/read", "params": {"refreshToken": true}});
    writeln!(input, "{}\n{ask}", json!({"method": "initialized"})).ok()?;
    heard(&lines, 2, until)?;
    // Without more to come it ends by itself, after what it has to write.
    drop(input);
    let until = Instant::now() + Duration::from_secs(2);
    while matches!(process.try_wait(), Ok(None)) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    Some(())
}

fn lines(output: impl Read + Send + 'static) -> Receiver<Value> {
    let (tell, lines) = channel();
    std::thread::spawn(move || {
        let mut output = BufReader::new(output);
        loop {
            let mut line = Vec::new();
            match output.by_ref().take(MOST).read_until(b'\n', &mut line) {
                Ok(1..) => {}
                _ => return,
            }
            if serde_json::from_slice(&line).is_ok_and(|said| tell.send(said).is_err()) {
                return;
            }
        }
    });
    lines
}

/// The result the request with this number is answered with.
fn heard(lines: &Receiver<Value>, id: u32, until: Instant) -> Option<Value> {
    loop {
        let left = until.saturating_duration_since(Instant::now());
        let mut said = lines.recv_timeout(left).ok()?;
        // A request of its own may have the same number.
        if said["id"] == id && said.get("method").is_none() {
            return said.get_mut("result").map(Value::take);
        }
    }
}

/// A job with `process` in it and all it starts, which end with the job.
fn job(process: &Child) -> io::Result<OwnedHandle> {
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: a job without a name, owned at once; the process handle is open as long as `process`, and the structure is the one
    // its class takes, with its size.
    unsafe {
        let job = CreateJobObjectW(None, PCWSTR::null())?;
        let owned = OwnedHandle::from_raw_handle(job.0);
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&limits).cast(),
            size_of_val(&limits) as u32,
        )?;
        AssignProcessToJobObject(job, HANDLE(process.as_raw_handle()))?;
        Ok(owned)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::wallet::tests::Folder;

    /// Codex's file with this sign-in in it.
    pub fn sign_in(folder: &Path, access: &str, account: &str) {
        let file = json!({
            "auth_mode": "chatgpt",
            "OPENAI_API_KEY": null,
            "tokens": {"id_token": "", "access_token": access, "refresh_token": "codex-own", "account_id": account},
        });
        fs::write(folder.join("auth.json"), file.to_string()).unwrap();
    }

    #[test]
    fn its_sign_in_is_read_without_what_renews_it() {
        let folder = Folder::new();
        let codex = Codex::of(Some(folder.0.clone()), || ());
        assert_eq!(codex.read(), None);
        sign_in(&folder.0, "codex-1", "acc");
        let session = codex.read().unwrap();
        assert_eq!((&*session.access, &*session.account), ("codex-1", "acc"));
        assert_eq!(session.refresh, "");
        assert_eq!(Codex::default().read(), None);
    }

    #[test]
    fn an_answer_is_told_from_what_else_it_says() {
        let said = [
            json!({"method": "account/updated", "params": {}}),
            json!({"id": 2, "method": "something/ask", "params": {}}),
            json!({"id": 1, "result": {}}),
            json!({"id": 2, "result": {"account": null}}),
        ];
        let said: String = said.iter().map(|s| format!("{s}\n")).collect();
        let until = Instant::now() + Duration::from_secs(5);
        let hear = lines(io::Cursor::new(format!("not JSON\n{said}")));
        assert_eq!(heard(&hear, 2, until), Some(json!({"account": null})));
        assert_eq!(heard(&hear, 3, until), None, "it has ended");
        let refused = lines(io::Cursor::new("{\"id\":2,\"error\":{}}\n"));
        assert_eq!(heard(&refused, 2, until), None);
    }
}
