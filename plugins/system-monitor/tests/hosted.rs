//! The acceptance of 08 that needs services Windows runs: they are put there, started, stopped and taken away again, and so
//! only in a virtual machine that can be set back. None of it begins anywhere else:
//!
//!   set SM_RESTORABLE=1
//!   hosted.exe --ignored --test-threads=1 --nocapture puts_them_there      as an administrator, and then the others
//!
//! The services are this program too (`service_host`). Each writes down what it is told to do, and when.
#![cfg(windows)]

mod person;
mod sample;

use std::collections::BTreeSet;
use std::io::Write as _;
use std::net::Ipv6Addr;
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime};

use person::{history, only_where_it_can_be_set_back, pause, until, Person, Place, LONG};
use sample::{again, Sample};
use serde_json::json;
use system_monitor::words::{self, Word};
use system_monitor::{links, services};
use windows::core::{w, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Services::*;
use windows::Win32::System::SystemInformation::{GetSystemTime, SetSystemTime};
use windows::Win32::System::Time::FileTimeToSystemTime;

const ENTER: u16 = 0x0d;
const HOME: u16 = 0x24;
const END: u16 = 0x23;
const DOWN: u16 = 0x28;
const MENU: u16 = 0x5d;

/// What they write is here, one file for each.
const FOLDER: &str = r"C:\smtest\services";
const SECRET: &str = "7f3a9c52inthecommand";
const ACCOUNT: &str = "smsvc";
const ABOUT: &str = "7f3a9c52about, as it is written.";
const ALL_RIGHTS: &str = "CCDCLCSWRPWPDTLOCRSDRCWDWO";
/// To ask how it is, and what is written of it.
const TO_LOOK: &str = "CCLCSWLORC";
/// That, and to start, stop and hold it. Nothing of it can be changed with this.
const TO_USE: &str = "CCLCSWRPWPDTLOCRRC";

fn t(word: Word) -> String {
    word.text().to_string()
}

fn seconds(n: u64) -> Duration {
    Duration::from_secs(n)
}

// --- the service itself ---

fn notes(name: &str, what: &str) {
    let path = Path::new(FOLDER).join(format!("{}.txt", &name[..name.len().min(40)]));
    let mut file = std::fs::OpenOptions::new();
    let file = file.create(true).append(true).open(path);
    let since = SystemTime::UNIX_EPOCH.elapsed().unwrap().as_millis();
    let _ = writeln!(file.unwrap(), "{since} {what}");
}

struct Own {
    name: String,
    status: OnceLock<usize>,
    is: std::sync::atomic::AtomicU32,
}

fn tells(own: &Own, state: SERVICE_STATUS_CURRENT_STATE) {
    own.is.store(state.0, std::sync::atomic::Ordering::SeqCst);
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS | SERVICE_WIN32_SHARE_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: SERVICE_ACCEPT_STOP
            | SERVICE_ACCEPT_PAUSE_CONTINUE
            | SERVICE_ACCEPT_PARAMCHANGE,
        ..Default::default()
    };
    let handle = *own.status.get().unwrap() as *mut _;
    // SAFETY: the handle is that of this service, and is never closed.
    unsafe { SetServiceStatus(SERVICE_STATUS_HANDLE(handle), &status).unwrap() };
}

unsafe extern "system" fn is_told(
    control: u32,
    _: u32,
    _: *mut core::ffi::c_void,
    own: *mut core::ffi::c_void,
) -> u32 {
    // SAFETY: what `begins` gave for this, and it is never freed.
    let own = unsafe { &*(own as *const Own) };
    notes(&own.name, &format!("control {control}"));
    match control {
        SERVICE_CONTROL_STOP => tells(own, SERVICE_STOPPED),
        SERVICE_CONTROL_PAUSE => tells(own, SERVICE_PAUSED),
        SERVICE_CONTROL_CONTINUE => tells(own, SERVICE_RUNNING),
        _ => tells(
            own,
            SERVICE_STATUS_CURRENT_STATE(own.is.load(std::sync::atomic::Ordering::SeqCst)),
        ),
    }
    0
}

unsafe extern "system" fn begins(_: u32, words: *mut PWSTR) {
    // SAFETY: the first word is the name, as Windows says.
    let name = unsafe { (*words).to_string() }.unwrap();
    let own: &'static Own = Box::leak(Box::new(Own {
        name: name.clone(),
        status: OnceLock::new(),
        is: Default::default(),
    }));
    let wide = HSTRING::from(&name);
    let with = Some(own as *const Own as *const _);
    // SAFETY: `own` is never freed.
    let handle = unsafe { RegisterServiceCtrlHandlerExW(&wide, Some(is_told), with) }.unwrap();
    own.status.set(handle.0 as usize).unwrap();
    notes(&name, &format!("runs {}", std::process::id()));
    tells(own, SERVICE_RUNNING);
}

/// The sample processes, which are this program too.
#[test]
#[ignore = "only for the tests to start"]
fn sample() {
    sample::does();
}

/// As Windows starts it, with the word `names=A,B` or `names=A*100` in the command line.
#[test]
#[ignore = "only for Windows to start"]
fn service_host() {
    let all = std::env::args().find_map(|word| Some(word.strip_prefix("names=")?.to_owned()));
    let all = all.expect("no names");
    let names: Vec<String> = match all.split_once('*') {
        Some((name, count)) => (0..count.parse().unwrap())
            .map(|n: usize| format!("{name}{n:02}"))
            .collect(),
        None => all.split(',').map(str::to_owned).collect(),
    };
    // Whoever has two of them has a connection too.
    let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = door.local_addr().unwrap().port();
    std::fs::write(
        Path::new(FOLDER).join(format!("{}.port", names[0])),
        port.to_string(),
    )
    .unwrap();
    let mut wide: Vec<Vec<u16>> = names
        .iter()
        .map(|name| name.encode_utf16().chain([0]).collect())
        .collect();
    let mut table: Vec<_> = wide
        .iter_mut()
        .map(|name| SERVICE_TABLE_ENTRYW {
            lpServiceName: PWSTR(name.as_mut_ptr()),
            lpServiceProc: Some(begins),
        })
        .collect();
    table.push(SERVICE_TABLE_ENTRYW::default());
    // SAFETY: the table ends with an empty one, and outlives the call.
    unsafe { StartServiceCtrlDispatcherW(table.as_ptr()).unwrap() };
}

// --- to put them there and to take them away ---

struct Closed(SC_HANDLE);

impl Drop for Closed {
    fn drop(&mut self) {
        // SAFETY: closed once.
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

fn manager(rights: u32) -> Closed {
    // SAFETY: a call by value.
    Closed(unsafe { OpenSCManagerW(None, None, rights) }.unwrap())
}

fn is_administrator() -> bool {
    // SAFETY: a call by value.
    let of = unsafe { OpenSCManagerW(None, None, SC_MANAGER_CREATE_SERVICE) };
    of.map(Closed).is_ok()
}

fn of(name: &str, rights: u32) -> windows::core::Result<Closed> {
    let manager = manager(SC_MANAGER_CONNECT);
    // SAFETY: the name outlives the call.
    unsafe { OpenServiceW(manager.0, &HSTRING::from(name), rights) }.map(Closed)
}

fn command(names: &str) -> String {
    let own = std::env::current_exe().unwrap();
    let own = own.to_str().unwrap();
    format!(r#""{own}" service_host --exact --ignored --nocapture names={names}"#)
}

/// All that one of that name may be made to run, by this test alone.
fn commands(name: &str) -> Vec<String> {
    match name {
        // Without the marks around it, and with a space in it.
        "SmUnquoted" => vec![command(name)
            .replace('"', "")
            .replace(r"\bin\", r"\with space\")],
        "SmNet" => vec![r"\\127.0.0.1\smshare\hosted.exe names=SmNet".to_owned()],
        "SmSecret" => vec![format!("{} pass={SECRET}", command(name))],
        "SmPairA" | "SmPairB" => vec![command("SmPairA,SmPairB")],
        "SmAgain" => vec![command(name), format!("{} the-second", command(name))],
        _ if name.starts_with("SmMany") => vec![command("SmMany*100")],
        _ => vec![command(name)],
    }
}

struct New<'a> {
    name: String,
    display: &'a str,
    kind: ENUM_SERVICE_TYPE,
    start: SERVICE_START_TYPE,
    command: String,
    about: &'a str,
    account: Option<(&'a str, &'a str)>,
    /// For whom what is denied.
    rights: Option<String>,
}

impl New<'_> {
    fn of(name: &str) -> New<'static> {
        New {
            name: name.to_owned(),
            display: "",
            kind: SERVICE_WIN32_OWN_PROCESS,
            start: SERVICE_DEMAND_START,
            command: commands(name).remove(0),
            about: "",
            account: None,
            rights: None,
        }
    }

    fn put(self) {
        only_where_it_can_be_set_back();
        let manager = manager(SC_MANAGER_CREATE_SERVICE);
        let display = match self.display {
            "" => format!("Shown {}", &self.name[..self.name.len().min(200)]),
            other => other.to_owned(),
        };
        let (account, password) = self
            .account
            .map(|(name, word)| (HSTRING::from(name), HSTRING::from(word)))
            .unzip();
        let null = PCWSTR::null();
        // What is denied comes first. The person that runs the tests uses them without being an administrator.
        let denied = self.rights.unwrap_or_default();
        let me = me();
        let rights = format!(
            "D:{denied}(A;;{ALL_RIGHTS};;;BA)(A;;{ALL_RIGHTS};;;SY)(A;;{TO_USE};;;{me})(A;;{TO_LOOK};;;WD)"
        );
        // SAFETY: all outlive the calls; what Windows made of the text is freed once.
        unsafe {
            let made = CreateServiceW(
                manager.0,
                &HSTRING::from(&self.name),
                &HSTRING::from(display),
                SERVICE_ALL_ACCESS,
                self.kind,
                self.start,
                SERVICE_ERROR_NORMAL,
                &HSTRING::from(self.command),
                null,
                None,
                null,
                account.as_ref().map_or(null, |of| PCWSTR(of.as_ptr())),
                password.as_ref().map_or(null, |of| PCWSTR(of.as_ptr())),
            );
            let made = Closed(made.unwrap_or_else(|e| panic!("{}: {e}", self.name)));
            if !self.about.is_empty() {
                let mut about: Vec<u16> = self.about.encode_utf16().chain([0]).collect();
                let about = SERVICE_DESCRIPTIONW {
                    lpDescription: PWSTR(about.as_mut_ptr()),
                };
                let about = Some(&raw const about as *const _);
                ChangeServiceConfig2W(made.0, SERVICE_CONFIG_DESCRIPTION, about).unwrap();
            }
            let mut of = PSECURITY_DESCRIPTOR::default();
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &HSTRING::from(rights),
                SDDL_REVISION_1,
                &mut of,
                None,
            )
            .unwrap();
            SetServiceObjectSecurity(made.0, DACL_SECURITY_INFORMATION, of).unwrap();
            LocalFree(Some(HLOCAL(of.0)));
        }
    }
}

fn starts(name: &str) {
    only_where_it_can_be_set_back();
    let of = of(name, SERVICE_START).unwrap();
    assert!(is_own(name), "{name} is not of this test");
    // SAFETY: a call by value.
    unsafe { StartServiceW(of.0, None).unwrap_or_else(|e| panic!("{name}: {e}")) };
}

fn state(name: &str) -> SERVICE_STATUS_CURRENT_STATE {
    let mut is = SERVICE_STATUS::default();
    // SAFETY: the place outlives the call.
    unsafe { QueryServiceStatus(of(name, SERVICE_QUERY_STATUS).unwrap().0, &mut is).unwrap() };
    is.dwCurrentState
}

fn told(name: &str, control: u32, rights: u32) {
    only_where_it_can_be_set_back();
    let of = of(name, rights).unwrap();
    assert!(is_own(name), "{name} is not of this test");
    let mut is = SERVICE_STATUS::default();
    // SAFETY: the place outlives the call.
    unsafe { ControlService(of.0, control, &mut is).unwrap() };
}

fn stops(name: &str) {
    told(name, SERVICE_CONTROL_STOP, SERVICE_STOP);
    until("the end of it", LONG, || {
        (state(name) == SERVICE_STOPPED).then_some(())
    });
}

/// None when there is no such service. Whatever else is wrong is not taken for that.
fn of_any(name: &str, rights: u32) -> Option<Closed> {
    match of(name, rights) {
        Ok(of) => Some(of),
        Err(e) if e.code() == ERROR_SERVICE_DOES_NOT_EXIST.to_hresult() => None,
        Err(e) => panic!("{name}: {e}"),
    }
}

fn is_there(name: &str) -> bool {
    of_any(name, SERVICE_START).is_some()
}

/// Whether it was put there by [`New::put`]: it runs this very program, with the very words this test gives one of that name.
/// It is asked of the registry, as some of them do not say what they run.
fn is_own(name: &str) -> bool {
    let key = HSTRING::from(format!(r"SYSTEM\CurrentControlSet\Services\{name}"));
    let mut path = vec![0_u16; 1024];
    let read = loop {
        let mut bytes = size_of_val(&path[..]) as u32;
        // SAFETY: the place is of the length said, and all outlive the call.
        let read = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                &key,
                w!("ImagePath"),
                RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND,
                None,
                Some(path.as_mut_ptr().cast()),
                Some(&mut bytes),
            )
        };
        if read != ERROR_MORE_DATA || path.len() > 1 << 16 {
            break read;
        }
        // At least twice as long, whatever it says: it may be another by the next time.
        path.resize((path.len() * 2).max(bytes as usize / 2 + 1), 0);
    };
    let long = path.iter().position(|unit| *unit == 0);
    let path = String::from_utf16_lossy(&path[..long.unwrap_or(path.len())]);
    read.is_ok() && commands(name).contains(&path)
}

fn removes(name: &str) {
    only_where_it_can_be_set_back();
    let rights = SERVICE_STOP | SERVICE_START | windows::Win32::Storage::FileSystem::DELETE.0;
    if let Some(of) = of_any(name, rights) {
        assert!(is_own(name), "{name} is not of this test");
        let mut is = SERVICE_STATUS::default();
        // SAFETY: the place outlives the calls.
        unsafe {
            let _ = ControlService(of.0, SERVICE_CONTROL_STOP, &mut is);
            DeleteService(of.0).unwrap();
        }
    }
    until("the end of it", LONG, || (!is_there(name)).then_some(()));
}

fn long_name() -> String {
    format!("SmLong{}", "n".repeat(250))
}

const GONE: usize = 60;
const TIMES: usize = 10;

fn many() -> impl Iterator<Item = String> {
    (0..100).map(|n| format!("SmMany{n:02}"))
}

fn gone() -> impl Iterator<Item = String> {
    (0..GONE).map(|n| format!("SmGone{n:02}"))
}

fn all_names() -> Vec<String> {
    let few = [
        "SmPlain",
        "SmAuto",
        "SmLate",
        "SmDisabled",
        "SmTrigger",
        "SmUnquoted",
        "SmBare",
        "SmNet",
        "SmHidden",
        "SmRefused",
        "SmSecret",
        "SmPairA",
        "SmPairB",
        "SmAgain",
    ];
    let few = few.into_iter().map(str::to_owned).chain([long_name()]);
    few.chain(many()).chain(gone()).collect()
}

fn output(line: &[&str]) -> String {
    let done = Command::new(line[0]).args(&line[1..]).output().unwrap();
    assert!(done.status.success(), "{line:?}: {done:?}");
    String::from_utf8_lossy(&done.stdout).into_owned()
}

/// The person that runs this, by number.
fn me() -> &'static str {
    static ME: OnceLock<String> = OnceLock::new();
    ME.get_or_init(|| {
        let me = output(&["whoami.exe", "/user", "/fo", "csv", "/nh"]);
        let me = me.trim().trim_matches('"').rsplit('"').next().unwrap();
        assert!(me.starts_with("S-1-5-21"), "{me}");
        me.to_owned()
    })
}

/// With SM_PASSWORD, that of the account the script made for one of them.
#[test]
#[ignore = "only in a virtual machine"]
fn puts_them_there() {
    only_where_it_can_be_set_back();
    std::fs::create_dir_all(FOLDER).unwrap();
    all_names().iter().for_each(|name| removes(name));
    let me = me();
    let computer = std::env::var("COMPUTERNAME").unwrap();
    let shown = format!("Of {computer} and {ACCOUNT}x at 192.0.2.7");
    let password = std::env::var("SM_PASSWORD").unwrap();
    let account = format!(r".\{ACCOUNT}");
    New {
        about: ABOUT,
        ..New::of("SmPlain")
    }
    .put();
    New {
        start: SERVICE_AUTO_START,
        ..New::of("SmAuto")
    }
    .put();
    New {
        start: SERVICE_AUTO_START,
        ..New::of("SmLate")
    }
    .put();
    output(&["sc.exe", "config", "SmLate", "start=", "delayed-auto"]);
    New {
        start: SERVICE_DISABLED,
        ..New::of("SmDisabled")
    }
    .put();
    New::of("SmTrigger").put();
    output(&["sc.exe", "triggerinfo", "SmTrigger", "start/networkon"]);
    New::of("SmUnquoted").put();
    New::of("SmBare").put();
    New::of(&long_name()).put();
    New::of("SmNet").put();
    New {
        rights: Some(format!("(D;;LC;;;{me})")),
        ..New::of("SmHidden")
    }
    .put();
    New {
        rights: Some(format!("(D;;CC;;;{me})")),
        ..New::of("SmRefused")
    }
    .put();
    New {
        display: &shown,
        about: ABOUT,
        account: Some((&account, &password)),
        ..New::of("SmSecret")
    }
    .put();
    for name in ["SmPairA", "SmPairB"] {
        New {
            kind: SERVICE_WIN32_SHARE_PROCESS,
            ..New::of(name)
        }
        .put();
    }
    for name in many() {
        New {
            kind: SERVICE_WIN32_SHARE_PROCESS,
            ..New::of(&name)
        }
        .put();
    }
    gone().for_each(|name| New::of(&name).put());
    let few = [
        "SmPlain",
        "SmBare",
        "SmRefused",
        "SmSecret",
        "SmPairA",
        "SmPairB",
    ];
    let started: Vec<String> = few.into_iter().map(str::to_owned).chain(many()).collect();
    started.iter().for_each(|name| starts(name));
    until("all of them", LONG, || {
        started
            .iter()
            .all(|name| state(name) == SERVICE_RUNNING)
            .then_some(())
    });
}

#[test]
#[ignore = "only in a virtual machine"]
fn takes_them_away() {
    only_where_it_can_be_set_back();
    all_names().iter().for_each(|name| removes(name));
}

/// What asks a service at once, which this tool never does: with it, it is seen that this would be noted.
#[test]
#[ignore = "only in a virtual machine"]
fn asks_for_its_state() {
    only_where_it_can_be_set_back();
    println!("process {}", std::process::id());
    told("SmPlain", SERVICE_CONTROL_INTERROGATE, SERVICE_INTERROGATE);
}

// --- somebody looks at them ---

fn open(place: &Place) -> Person {
    only_where_it_can_be_set_back();
    place.wish("clipboard");
    let exe = Path::new(env!("CARGO_BIN_EXE_system-monitor-plugin"));
    let person = place.open(exe);
    person.stays_back();
    person
}

fn row(person: &Person, words: &str) -> Option<String> {
    Some(person.row(words)?.name)
}

fn waits_for_row(person: &Person, words: &str, also: &str) -> String {
    until(&format!("“{words}” with “{also}”"), LONG, || {
        row(person, words).filter(|row| row.contains(also))
    })
}

/// The row of that service, with its name looked for.
fn finds(person: &Person, name: &str, also: &str) -> String {
    let looked: String = name.chars().take(40).collect();
    person.searches(&t(words::SERVICES_SEARCH), &looked);
    waits_for_row(person, &format!("服务名称 {name}"), also)
}

fn field(person: &Person, name: Word) -> String {
    let start = words::IS.with(&[&name.text(), ""]);
    until(&name.text(), LONG, || {
        let mut all = person.things().into_iter();
        all.find_map(|x| Some(x.name.strip_prefix(&*start)?.to_owned()))
    })
}

fn looks_closer(person: &Person, name: &str) {
    finds(person, name, "");
    person.presses_row(&format!("服务名称 {name}"));
    person.key(ENTER);
    let shown = words::IS.with(&[&words::SERVICE_NAME.text(), name]);
    person.waits_for(&shown, LONG);
}

fn closes(person: &Person) {
    person.presses_last(&t(words::CLOSE));
}

/// SM-REQ-801 to 806, 835, SM-EDGE-807, 812.
#[test]
#[ignore = "only in a virtual machine"]
fn they_are_there_as_they_are() {
    let place = Place::new("hosted");
    let person = open(&place);
    person.presses(&t(words::SERVICES));
    for (name, start) in [
        ("SmPlain", words::START_MANUAL),
        ("SmAuto", words::START_AUTOMATIC),
        ("SmLate", words::START_LATE),
        ("SmDisabled", words::START_DISABLED),
    ] {
        finds(
            &person,
            name,
            &format!("启动类型 {}，进程编号", start.text()),
        );
    }
    let row = finds(&person, "SmTrigger", &t(words::START_MANUAL));
    assert!(row.contains(&t(words::HAS_TRIGGER)), "{row}");
    finds(&person, &long_name(), &t(words::SERVICE_STOPPED));

    looks_closer(&person, "SmPlain");
    let own = std::env::current_exe().unwrap();
    let own = own.to_str().unwrap();
    assert_eq!(field(&person, words::STARTUP_PATH), own);
    assert_eq!(field(&person, words::SERVICE_ABOUT), ABOUT);
    assert_eq!(field(&person, words::SERVICE_KIND), t(words::KIND_OWN));
    assert_eq!(field(&person, words::SERVICE_ACCOUNT), "LocalSystem");
    assert!(field(&person, words::SERVICE_COMMAND).contains("names=SmPlain"));
    closes(&person);
    looks_closer(&person, "SmBare");
    assert_eq!(field(&person, words::SERVICE_ABOUT), t(words::BLANK));
    closes(&person);
    // Which of its words are the program's is a guess.
    looks_closer(&person, "SmUnquoted");
    let path = field(&person, words::STARTUP_PATH);
    println!("without marks: {path}");
    assert!(path.starts_with(&t(words::UNSURE)), "{path}");
    closes(&person);
    looks_closer(&person, "SmNet");
    println!("far away: {}", field(&person, words::STARTUP_PATH));
    for of in [words::OF_DESCRIPTION, words::OF_COMPANY, words::VERSION] {
        let is = field(&person, of);
        assert!(is.contains(&t(words::NOT_READ)), "{is}");
    }
    closes(&person);
    looks_closer(&person, "SmSecret");
    assert_eq!(
        field(&person, words::SERVICE_ACCOUNT),
        format!(r".\{ACCOUNT}")
    );
    closes(&person);

    // One may not be asked about, and of the other Windows says nothing at all.
    let row = finds(&person, "SmRefused", &t(words::SERVICE_RUNNING));
    assert!(row.contains(&t(words::UNAVAILABLE)), "{row}");
    looks_closer(&person, "SmRefused");
    for of in [
        words::SERVICE_ABOUT,
        words::SERVICE_COMMAND,
        words::SERVICE_ACCOUNT,
    ] {
        println!("refused: {}", field(&person, of));
        assert!(field(&person, of).contains(&t(words::UNAVAILABLE)));
    }
    closes(&person);
    person.searches(&t(words::SERVICES_SEARCH), "SmHidden");
    person.waits_for(&t(words::SERVICES_NONE_FOUND), LONG);
    let what = words::SERVICES_REFUSED.text().replace("有 {} ", "");
    let all = person.things();
    // An administrator is not told that one could see it.
    let count = all.iter().filter(|x| x.name.contains(&*what)).count();
    assert_eq!(count, usize::from(!is_administrator()));
    assert!(person.finds(&t(words::SERVICES_WHAT)));
    person.quits();
}

/// SM-REQ-807, 828, SM-EDGE-806. A service is made in it, which needs an administrator.
#[test]
#[ignore = "only in a virtual machine"]
fn what_is_done_elsewhere_is_seen() {
    let name = "SmAgain";
    removes(name);
    New {
        about: "The first words.",
        ..New::of(name)
    }
    .put();
    let place = Place::new("hosted-again");
    let person = open(&place);
    person.presses(&t(words::SERVICES));
    looks_closer(&person, name);
    let is = |of: Word, what: &str| {
        let whole = words::IS.with(&[&of.text(), what]);
        let began = Instant::now();
        person.waits_for(&whole, seconds(8));
        println!("{whole}: after {:?}", began.elapsed());
    };
    starts(name);
    is(words::SERVICE_STATE, &words::SERVICE_RUNNING.text());
    let pid = field(&person, words::OF_PID);
    assert!(pid.parse::<u32>().is_ok(), "{pid}");
    told(name, SERVICE_CONTROL_PAUSE, SERVICE_PAUSE_CONTINUE);
    is(words::SERVICE_STATE, &words::SERVICE_PAUSED.text());
    stops(name);
    is(words::SERVICE_STATE, &words::SERVICE_STOPPED.text());
    is(words::OF_PID, &words::NOT_RUNNING.text());
    output(&["sc.exe", "config", name, "start=", "disabled"]);
    is(words::SERVICE_START, &words::START_DISABLED.text());

    removes(name);
    person.waits_for(&t(words::SERVICE_GONE), seconds(8));
    let lost = words::SERVICE_LOST.text().replace("{}", "");
    person.waits_for(&lost, LONG);
    assert!(person.row(&format!("服务名称 {name}")).is_none());
    New {
        about: "Quite other ones.",
        command: commands(name).remove(1),
        account: Some((r"NT AUTHORITY\LocalService", "")),
        ..New::of(name)
    }
    .put();
    is(words::SERVICE_ABOUT, "Quite other ones.");
    assert!(field(&person, words::SERVICE_COMMAND).contains("the-second"));
    assert!(field(&person, words::SERVICE_ACCOUNT).contains("LocalService"));
    assert_eq!(field(&person, words::SERVICE_START), t(words::START_MANUAL));
    assert!(!person.finds("The first words"));
    removes(name);
    person.quits();
}

/// SM-REQ-808, 813: they really stop while it is asked, and others get the numbers of their processes.
#[test]
#[ignore = "only in a virtual machine"]
fn whoever_gets_the_number_of_one_that_stopped_is_not_its_process_ten_times() {
    only_where_it_can_be_set_back();
    // All of them are of this test, or none is started.
    gone().for_each(|name| assert!(is_own(&name), "{name} is not of this test"));
    gone().for_each(|name| starts(&name));
    let numbers: Vec<u32> = gone()
        .map(|name| {
            until("it to run", LONG, || {
                (state(&name) == SERVICE_RUNNING).then_some(())
            });
            let said = output(&["sc.exe", "queryex", &name]);
            let line = said.lines().find(|l| l.trim().starts_with("PID")).unwrap();
            line.rsplit(' ')
                .find(|w| !w.is_empty())
                .unwrap()
                .parse()
                .unwrap()
        })
        .collect();
    let place = Place::new("hosted-gone");
    // By the process, the last first: any that is said to run in `where.exe` comes before those of this program, and those
    // that run in none come last. So it is seen without going through all of them.
    let items = json!({"services_sort": "process", "services_order": "falling"});
    let all = json!({"format": 1, "saved": 1, "items": items});
    place.put("settings.json", all.to_string().as_bytes());
    let person = open(&place);
    person.presses(&t(words::SERVICES));
    for (name, pid) in gone().zip(&numbers) {
        finds(
            &person,
            &name,
            &format!("进程编号 {pid}，进程名称 hosted.exe"),
        );
    }
    // All of them are looked for now, and not only the last.
    person.searches(&t(words::SERVICES_SEARCH), "SmGone");
    let found = words::SERVICES_FOUND.text();
    let found = found.split("，").next().unwrap();
    person.waits_for(&found.replace("{}", &GONE.to_string()), LONG);
    until("the first of them", LONG, || {
        let rows = person.rows();
        let row = rows.iter().find(|row| row.name.contains("SmGone"));
        row.filter(|row| row.name.contains("hosted.exe")).map(drop)
    });
    let before = place.said("services.txt").len();
    place.wish("service-waits");
    until("the numbers were read", LONG, || {
        (place.said("services.txt").len() > before).then_some(())
    });
    gone().for_each(|name| stops(&name));
    let second = again(&numbers, TIMES, seconds(150));
    println!("{} numbers were given again", second.len());
    assert!(second.len() >= TIMES);
    place.unwish("service-waits");
    let names: Vec<_> = gone().collect();
    person.sees_all_the_while("SmGone", "where.exe", seconds(5));
    for made in &second {
        let at = numbers.iter().position(|n| *n == made.id()).unwrap();
        let row = finds(&person, &names[at], &t(words::SERVICE_STOPPED));
        assert!(
            row.ends_with(&format!("进程名称 {}", words::NOT_RUNNING.text())),
            "{row}"
        );
        assert!(!row.contains(&made.id().to_string()), "{row}");
    }
    person.presses(&t(words::PROCESSES));
    for made in &second {
        person.searches(&t(words::SEARCH), &made.id().to_string());
        let row = waits_for_row(&person, &format!("进程编号 {}", made.id()), "where.exe");
        assert!(!row.contains("服务"), "{row}");
    }
    person.quits();
}

/// SM-REQ-810, 811, 813, 826, SM-EDGE-811.
#[test]
#[ignore = "only in a virtual machine"]
fn a_hundred_are_in_one_process() {
    let place = Place::new("hosted-many");
    let person = open(&place);
    person.presses(&t(words::SERVICES));
    let row = finds(&person, "SmMany00", "hosted.exe");
    let pid = row
        .split("进程编号 ")
        .nth(1)
        .unwrap()
        .split('，')
        .next()
        .unwrap()
        .to_owned();
    person.presses(&t(words::PROCESSES));
    person.searches(&t(words::SEARCH), &pid);
    let own = format!("进程编号 {pid}");
    waits_for_row(&person, &own, "100 个服务");
    person.presses_row(&own);
    person.key(ENTER);
    person.goes_to(&t(words::SERVICES_OF_PROCESS));
    person.key(HOME);
    let mut seen = BTreeSet::new();
    for _ in 0..100 {
        let at = until("one of them", LONG, || {
            let mut all = person.rows().into_iter();
            all.find(|x| x.chosen == Some(true) && x.name.starts_with("服务 "))
        });
        seen.insert(at.name);
        person.key(DOWN);
    }
    assert!(many().all(|name| seen
        .iter()
        .any(|x| x.contains(&format!("服务名称 {name}，")))));
    person.key(END);
    person.key(ENTER);
    waits_for_row(&person, "服务名称 SmMany99", "");
    person.waits_without(&t(words::SERVICES_NONE_FOUND), LONG);

    // It is not known which of two has the connection.
    let port = std::fs::read_to_string(Path::new(FOLDER).join("SmPairA.port")).unwrap();
    person.presses(&t(words::LINKS));
    person.searches(&t(words::LINKS_SEARCH), &port);
    let own = format!("127.0.0.1:{port}");
    waits_for_row(&person, &own, "2 个服务");
    person.presses_row(&own);
    person.key(ENTER);
    person.waits_for(&t(words::LINK_OF_SEVERAL), LONG);
    person.quits();
}

/// SM-REQ-839 with the clipboard of the person signed in, and the history on.
#[test]
#[ignore = "only in a virtual machine"]
fn the_other_address_is_not_in_the_history() {
    // Before the history is looked at: that of a person is nobody's business.
    only_where_it_can_be_set_back();
    let place = Place::new("hosted-history");
    // Another one each time: one of an earlier run may still be in the history.
    let since = SystemTime::UNIX_EPOCH.elapsed().unwrap().as_millis();
    let part = |n: u32| (since >> (16 * n)) as u16;
    let address = Ipv6Addr::new(0xfe80, 0, 0, 0, 7, part(2), part(1), part(0)).to_string();
    let is_in = |all: &[String]| all.iter().any(|x| x.contains(&address));
    assert!(!is_in(&history()), "it was there before");
    let link = json!([{"only": true, "local": ["10.1.2.3", 0, 61001], "remote": [address, 7, 443],
        "state": 5, "owner": std::process::id(), "created": 1}]);
    place.wish_with("links.json", &link.to_string());
    let person = open(&place);
    place.unwish("clipboard");
    let known = format!("known-{}", std::process::id());
    let units: Vec<u16> = known.encode_utf16().collect();
    system_monitor::clipboard::copy(&units).unwrap();
    pause(1500);
    person.presses(&t(words::LINKS));
    // Those of the other kinds are there as well, and it may be further down than what is drawn.
    person.searches(&t(words::LINKS_SEARCH), "61001");
    person.presses_row("10.1.2.3:61001");
    person.key(ENTER);
    person.presses(&t(words::COPY_REMOTE));
    let paste = || {
        output(&[
            "powershell.exe",
            "-NoProfile",
            "-Command",
            "Get-Clipboard -Raw",
        ])
    };
    until("the address", LONG, || {
        (paste().trim() == format!("{address}%7")).then_some(())
    });
    pause(1500);
    let all = history();
    // What else is in it is nobody's business: only how many there are is told.
    let count = all.len();
    let is_known = all.iter().any(|x| x.contains(&known));
    assert!(is_known, "the known one is not among {count}");
    assert!(!is_in(&all), "the address is among {count}");
    person.quits();
}

/// The clock of the computer, which is right again when this is dropped, but for the time between.
struct Clock {
    then: SystemTime,
    since: Instant,
}

impl Clock {
    fn ten_years_back() -> Clock {
        only_where_it_can_be_set_back();
        // SAFETY: the place outlives the calls.
        unsafe {
            let (now, since) = (SystemTime::now(), Instant::now());
            let then = GetSystemTime();
            let back = SYSTEMTIME {
                wYear: then.wYear - 10,
                // There is none in most years.
                wDay: then.wDay.min(28),
                ..then
            };
            SetSystemTime(&back).unwrap();
            // Only now is there something to put right.
            Clock { then: now, since }
        }
    }
}

impl Drop for Clock {
    fn drop(&mut self) {
        let now = self.then + self.since.elapsed();
        let since = now.duration_since(SystemTime::UNIX_EPOCH).unwrap();
        let ticks = since.as_nanos() as u64 / 100 + 116_444_736_000_000_000;
        let now = FILETIME {
            dwLowDateTime: ticks as u32,
            dwHighDateTime: (ticks >> 32) as u32,
        };
        let mut then = SYSTEMTIME::default();
        // SAFETY: both places outlive the calls.
        unsafe {
            FileTimeToSystemTime(&now, &mut then).unwrap();
            SetSystemTime(&then).unwrap();
        }
    }
}

/// SM-SAFE-05 in 08: ten years back, whoever gets the number is older than the connection. The connections are made up:
/// Windows does not give a number to others as long as there is a real one of it.
#[test]
#[ignore = "only in a virtual machine"]
fn a_clock_set_back_makes_nobody_the_owner() {
    only_where_it_can_be_set_back();
    let place = Place::new("hosted-clock");
    let first: Vec<_> = (0..GONE).map(|_| Sample::new("waits")).collect();
    let numbers: Vec<_> = first.iter().map(Sample::id).collect();
    let since = SystemTime::UNIX_EPOCH.elapsed().unwrap();
    let created = (since.as_nanos() / 100) as i64 + 116_444_736_000_000_000;
    let port = |n: usize| 61000 + n;
    let link = |(n, pid): (usize, &u32)| {
        json!({"only": true, "local": ["127.0.0.1", 0, port(n)], "remote": ["0.0.0.0", 0, 0], "state": 2,
            "owner": pid, "created": created})
    };
    let all: Vec<_> = numbers.iter().enumerate().map(link).collect();
    place.wish_with("links.json", &json!(all).to_string());
    let person = open(&place);
    person.presses(&t(words::LINKS));
    let looks_for = |n: usize| person.searches(&t(words::LINKS_SEARCH), &port(n).to_string());
    for (n, pid) in numbers.iter().enumerate() {
        looks_for(n);
        waits_for_row(&person, &format!("进程编号 {pid}"), "hosted.exe");
    }
    let clock = Clock::ten_years_back();
    drop(first);
    let second = again(&numbers, TIMES, seconds(150));
    println!("{} numbers were given again", second.len());
    let mut wrong = Vec::new();
    for made in &second {
        let n = numbers.iter().position(|n| *n == made.id()).unwrap();
        looks_for(n);
        let end = Instant::now() + seconds(3);
        while Instant::now() < end {
            let row = row(&person, &format!("127.0.0.1:{}", port(n))).unwrap_or_default();
            if row.contains("where.exe") {
                wrong.push(row);
            }
        }
        let row = row(&person, &format!("127.0.0.1:{}", port(n))).unwrap_or_default();
        if !row.contains(&t(words::UNSURE_PROCESS)) {
            wrong.push(row);
        }
    }
    drop(clock);
    assert!(second.len() >= TIMES && wrong.is_empty(), "{wrong:?}");
    person.quits();
}

// --- everything there is to press ---

/// All that can be done in both pages, one after the other, and then nothing for as many minutes as SM_MINUTES says. What
/// is noted meanwhile is looked at by whoever runs this.
#[test]
#[ignore = "only in a virtual machine"]
fn everything_is_pressed() {
    let place = Place::new("hosted-walk");
    let person = open(&place);
    println!("process {}", person.pid);
    // The data for the page of its own faults.
    let menu = |word: &str| {
        person.key(MENU);
        person.presses(word);
        pause(150);
    };
    for page in [words::SERVICES, words::LINKS] {
        person.presses(&t(page));
        until("a row", LONG, || (!person.rows().is_empty()).then_some(()));
        let is_services = page == words::SERVICES;
        let search = if is_services {
            words::SERVICES_SEARCH
        } else {
            words::LINKS_SEARCH
        };
        let columns: Vec<Word> = match is_services {
            true => services::table::COLUMNS.iter().map(|f| f.name()).collect(),
            // What is only where one is looked at closer has no title to press.
            false => {
                let all = links::table::COLUMNS.iter().map(|f| f.name());
                all.filter(|name| ![words::OF_PID, words::LINK_LOCAL].contains(name))
                    .collect()
            }
        };
        for column in &columns {
            for _ in 0..2 {
                let name = t(*column);
                let all = person.things().into_iter();
                let mut all =
                    all.filter(|x| x.name == name || x.name.starts_with(&format!("{name}，目前")));
                person.presses(&all.next().unwrap().name);
                pause(100);
            }
        }
        let only: &[Word] = match is_services {
            true => &[words::SERVICES_ONLY_RUNNING, words::SERVICES_ONLY_STOPPED],
            false => &[
                words::LINKS_ONLY_TCP,
                words::LINKS_ONLY_UDP,
                words::LINKS_ONLY_LISTENING,
                words::LINKS_ONLY_CONNECTED,
            ],
        };
        for only in only {
            person.presses(&t(*only));
            pause(200);
            person.presses(&t(words::SEARCH_AND_FILTER_CLEAR));
        }
        person.presses(&t(words::PAUSE));
        pause(1500);
        person.presses(&t(words::GO_ON));
        for looked in ["zzz", "SmPlain", "443", "7f3a9c52", "192"] {
            person.searches(&t(search), looked);
            pause(200);
        }
        let (looked, own) = match std::env::var("SM_REMOTE") {
            _ if is_services => ("SmSecret".to_owned(), "服务名称 SmSecret".to_owned()),
            // A connection to another computer.
            Ok(remote) => {
                let port = remote.rsplit(':').next().unwrap().to_owned();
                (port, remote)
            }
            Err(_) => ("135".to_owned(), "0.0.0.0:135".to_owned()),
        };
        person.searches(&t(search), &looked);
        waits_for_row(&person, &own, "");
        person.presses_row(&own);
        menu(&t(words::COPY_ROW));
        for column in &columns {
            menu(&words::COPY_CELL.with(&[&column.text()]));
        }
        person.key(ENTER);
        person.goes_to(&t(words::DETAILS));
        person.key(HOME);
        for _ in 0..25 {
            person.presses(&t(words::COPY_FIELD));
            person.key(DOWN);
        }
        if !is_services {
            person.presses(&t(words::COPY_REMOTE));
        }
        let things = person.things();
        let mut names: Vec<_> = things
            .iter()
            .filter(|x| {
                [
                    windows::Win32::UI::Accessibility::UIA_ButtonControlTypeId,
                    windows::Win32::UI::Accessibility::UIA_CheckBoxControlTypeId,
                ]
                .contains(&x.kind)
            })
            .map(|x| x.name.clone())
            .collect();
        names.dedup();
        println!("{} has these to press: {names:?}", t(page));
        closes(&person);
        person.presses_row(&own);
        person.presses(&t(words::GO_TO_PROCESS));
        pause(2500);
        person.presses(&t(page));
        // Whatever is wrong with what is asked.
        let why = t(words::UNAVAILABLE);
        let of_link = |kind: &str| words::IS.with(&[kind, &why]).to_string();
        let sources = match is_services {
            true => vec![
                ("services", words::SERVICES_LACK.with(&[&why]).to_string()),
                (
                    "service-configs",
                    words::SERVICE_CONFIGS_LACK.with(&[&why]).to_string(),
                ),
            ],
            false => vec![
                ("links-tcp4", of_link("TCP IPv4")),
                ("links-tcp6", of_link("TCP IPv6")),
                ("links-udp4", of_link("UDP IPv4")),
                ("links-udp6", of_link("UDP IPv6")),
            ],
        };
        // Each is told of by itself, and is over before the next.
        for (source, word) in sources {
            let wish = format!("{source}-fails");
            assert!(!person.finds(&word), "{word}");
            place.wish(&wish);
            person.waits_for(&word, seconds(60));
            place.unwish(&wish);
            person.waits_without(&word, seconds(60));
        }
    }
    // From a process to its service.
    person.presses(&t(words::PROCESSES));
    person.searches(&t(words::SEARCH), "hosted");
    let row = until("one of them", LONG, || {
        person
            .rows()
            .into_iter()
            .find(|x| x.name.contains("100 个服务"))
    });
    let pid = row
        .name
        .split("进程编号 ")
        .nth(1)
        .unwrap()
        .split('，')
        .next()
        .unwrap()
        .to_owned();
    person.presses_row(&format!("进程编号 {pid}"));
    person.key(ENTER);
    person.presses(&t(words::GO_TO_SERVICE));
    waits_for_row(&person, "服务名称 SmMany00", "");
    let minutes: u64 = std::env::var("SM_MINUTES").map_or(0, |n| n.parse().unwrap());
    for page in [words::SERVICES, words::LINKS] {
        person.presses(&t(page));
        pause(minutes * 30_000);
    }
    // Nothing of it is written down (SM-REQ-840).
    person.presses(&t(words::PRIVACY));
    person.presses(&t(words::ABOUT));
    pause(500);
    for name in place.names() {
        let text = place.read(&name).unwrap_or_default();
        let text = String::from_utf8_lossy(&text);
        for never in [SECRET, ACCOUNT, "7f3a9c52", "SmPlain", "SmMany", "192.168"] {
            assert!(!text.contains(never), "{never} in {name}");
        }
    }
    person.quits();
}
