//! Somebody at the window of a process that FinalTools' own host runs: what a screen reader is told, what it presses, and
//! what is in the files meanwhile.
#![allow(dead_code)]

pub mod unseen;

use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ft_plugin_run::host::Record;
use ft_plugin_run::Run;
use system_monitor::words::{Word, ABOUT, GENERAL, PRIVACY, SETTINGS};
use windows::core::{implement, w, Interface, BOOL, BSTR, HRESULT, HSTRING};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::LibraryLoader::LoadLibraryW;
use windows::Win32::System::Power::{
    SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
};
use windows::Win32::System::ProcessStatus::{
    K32EnumProcessModules, K32GetModuleFileNameExW, K32GetProcessMemoryInfo,
    PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::Variant::{VARIANT, VT_BSTR};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{SetActiveWindow, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const LONG: Duration = Duration::from_secs(20);

/// Whether the name is in the text as a word by itself: a short one may be a part of something else. What stands for a name
/// may have the letters of one.
pub fn has_word(text: &str, name: &str) -> bool {
    use system_monitor::words;
    let instead = [
        words::INSTEAD_COMPUTER.text(),
        words::INSTEAD_ACCOUNT.text(),
        words::INSTEAD_ADDRESS.text(),
        "%USERPROFILE%".into(),
    ];
    let mut text = text.to_owned();
    for of in &instead {
        text = text.replace(&**of, "<>");
    }
    let (text, name) = (text.to_lowercase(), name.to_lowercase());
    let letter = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    text.match_indices(&name).any(|(at, name)| {
        let (before, behind) = (&text[..at], &text[at + name.len()..]);
        !letter(before.chars().next_back()) && !letter(behind.chars().next())
    })
}

pub fn until<T>(what: &str, limit: Duration, mut found: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + limit;
    loop {
        if let Some(found) = found() {
            return found;
        }
        assert!(Instant::now() < end, "no {what} in {limit:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Nothing is sent or asked for with any of these. `iphlpapi` is not among them: it says which addresses this computer has,
/// which are not to be copied (SM-REQ-636).
pub const NETWORK: [&str; 6] = [
    "ws2_32", "mswsock", "winhttp", "wininet", "urlmon", "dnsapi",
];

/// The libraries a process holds.
pub fn modules(pid: u32) -> Vec<PathBuf> {
    // SAFETY: the buffers are as long as said and outlive the calls; the handle is closed once.
    unsafe {
        let rights = PROCESS_QUERY_INFORMATION | PROCESS_VM_READ;
        let process = OpenProcess(rights, false, pid).unwrap();
        // As many as there are: there may be more by the time they are asked for again.
        let mut all = vec![HMODULE::default(); 512];
        loop {
            let (size, mut need) = (size_of_val(&all[..]) as u32, 0);
            K32EnumProcessModules(process, all.as_mut_ptr(), size, &mut need).unwrap();
            let count = need as usize / size_of::<HMODULE>();
            let fits = count <= all.len();
            all.resize(count, HMODULE::default());
            if fits {
                break;
            }
        }
        let paths = all.iter().map(|module| {
            let mut path = [0; 1024];
            let length = K32GetModuleFileNameExW(Some(process), Some(*module), &mut path);
            PathBuf::from(String::from_utf16_lossy(&path[..length as usize]))
        });
        let paths = paths.collect();
        let _ = CloseHandle(process);
        paths
    }
}

/// A process that is ended is gone when each of its threads has run once more. The driver of a graphics card has some of
/// the lowest priority in every program that draws, and on a computer with work to do those wait for seconds.
fn hurry(pid: u32) {
    // SAFETY: a structure of the length said that outlives the calls; the handles are closed once.
    unsafe {
        let all = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0).unwrap();
        let mut thread = THREADENTRY32 {
            dwSize: size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        let mut is_one = Thread32First(all, &mut thread).is_ok();
        while is_one {
            if thread.th32OwnerProcessID == pid && thread.tpBasePri < 4 {
                let rights = THREAD_SET_INFORMATION | THREAD_QUERY_LIMITED_INFORMATION;
                if let Ok(own) = OpenThread(rights, false, thread.th32ThreadID) {
                    // Its number may be that of another program's by now.
                    if GetProcessIdOfThread(own) == pid {
                        let _ = SetThreadPriority(own, THREAD_PRIORITY_NORMAL);
                    }
                    let _ = CloseHandle(own);
                }
            }
            is_one = Thread32Next(all, &mut thread).is_ok();
        }
        let _ = CloseHandle(all);
    }
}

/// Loads a library into this process, and lets go of it.
pub fn load(library: &Path) {
    // SAFETY: only for libraries of the test's own, examples/planted.rs, of which nothing is called.
    unsafe {
        let library = LoadLibraryW(&HSTRING::from(library)).unwrap();
        FreeLibrary(library).unwrap();
    }
}

pub fn pause(milliseconds: u64) {
    std::thread::sleep(Duration::from_millis(milliseconds));
}

/// The process of the window, if that one runs which FinalTools started: the same program once more.
pub fn window_process(resident: u32) -> Option<u32> {
    // SAFETY: a structure of the length said that outlives the calls; the handle is closed once.
    unsafe {
        let all = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).unwrap();
        let mut process = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let (mut own, mut below) = (None, Vec::new());
        let mut is_one = Process32FirstW(all, &mut process).is_ok();
        while is_one {
            if process.th32ProcessID == resident {
                own = Some(process.szExeFile);
            } else if process.th32ParentProcessID == resident {
                below.push((process.th32ProcessID, process.szExeFile));
            }
            is_one = Process32NextW(all, &mut process).is_ok();
        }
        let _ = CloseHandle(all);
        let name = |of: [u16; 260]| of.into_iter().take_while(|c| *c != 0).collect::<Vec<_>>();
        let own = name(own?);
        let found = below.into_iter().find(|(_, of)| name(*of) == own);
        found.map(|(pid, _)| pid)
    }
}

/// The windows of a process, and of the one it has for them, that can be seen: a minimized one too.
pub fn windows(pid: u32) -> Vec<HWND> {
    let mut all = windows_of(pid);
    all.extend(window_process(pid).map(windows_of).unwrap_or_default());
    all
}

pub fn process_of(window: HWND) -> u32 {
    let mut of = 0;
    // SAFETY: a number that outlives the call.
    unsafe { GetWindowThreadProcessId(window, Some(&mut of)) };
    of
}

/// In MB.
pub fn private_working_set(pid: u32) -> f64 {
    let mut all = PROCESS_MEMORY_COUNTERS_EX2 {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
        ..Default::default()
    };
    // SAFETY: a structure of the length said that outlives the call, and a handle that is closed once.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).unwrap();
        let to = (&raw mut all).cast::<PROCESS_MEMORY_COUNTERS>();
        K32GetProcessMemoryInfo(process, to, all.cb).unwrap();
        CloseHandle(process).unwrap();
    }
    all.PrivateWorkingSetSize as f64 / 1048576.
}

/// How long it has had a processor to itself, all of them together.
pub fn processor_time(pid: u32) -> Duration {
    let mut times = [FILETIME::default(); 4];
    let [made, ended, kernel, user] = &mut times;
    // SAFETY: the places outlive the call, and the handle is closed once.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).unwrap();
        GetProcessTimes(process, made, ended, kernel, user).unwrap();
        CloseHandle(process).unwrap();
    }
    let of = |t: &FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    Duration::from_nanos((of(kernel) + of(user)) * 100)
}

/// The window that is never seen, of the process FinalTools started: what Windows has to say of the icon goes there.
pub fn unseen_window(resident: u32) -> HWND {
    until("the window of the icon", LONG, || find_unseen(resident))
}

pub fn find_unseen(resident: u32) -> Option<HWND> {
    let mut last = None;
    loop {
        let class = w!("FinalTools.SystemMonitor.Resident");
        // SAFETY: the text is written here, and a window that is gone gives an error.
        let next = unsafe { FindWindowExW(None, last, class, None) }.ok()?;
        if process_of(next) == resident {
            return Some(next);
        }
        last = Some(next);
    }
}

/// On a desktop that is not the usual one, Windows shows which keyboard is used in windows of its own, and makes them in the
/// process whose window has the keyboard. They can be there before that one.
fn is_of_windows(window: HWND) -> bool {
    let mut class = [0; 64];
    // SAFETY: a place that outlives the call.
    let long = unsafe { GetClassNameW(window, &mut class) } as usize;
    let class = String::from_utf16_lossy(&class[..long]);
    ["UAC_InputIndicatorOverlayWnd", "UAC Input Indicator"].contains(&class.as_str())
}

fn windows_of(pid: u32) -> Vec<HWND> {
    unsafe extern "system" fn each(window: HWND, found: LPARAM) -> BOOL {
        // SAFETY: `found` is the pair below, which outlives `EnumWindows`.
        unsafe {
            let found = &mut *(found.0 as *mut (u32, Vec<HWND>));
            let mut of = 0;
            GetWindowThreadProcessId(window, Some(&mut of));
            if of == found.0 && IsWindowVisible(window).as_bool() && !is_of_windows(window) {
                found.1.push(window);
            }
        }
        TRUE
    }
    let mut found = (pid, Vec::new());
    // On a desktop without any window yet this is an error, and there are none.
    // SAFETY: as above.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut found as isize)) };
    found.1
}

/// What changes a computer does not run on one somebody works at.
pub fn only_where_it_can_be_set_back() {
    let mut maker = [0_u16; 64];
    let mut bytes = size_of_val(&maker) as u32;
    // SAFETY: the place is of the length said and outlives the call.
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"HARDWARE\DESCRIPTION\System\BIOS"),
            w!("SystemManufacturer"),
            RRF_RT_REG_SZ,
            None,
            Some(maker.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    let maker = String::from_utf16_lossy(&maker);
    // Or one of GitHub's own, which is thrown away after the job.
    let is = |name: &str, what: &str| std::env::var(name).as_deref() == Ok(what);
    let is_hosted = is("GITHUB_ACTIONS", "true") && is("RUNNER_ENVIRONMENT", "github-hosted");
    let is_virtual = read.is_ok()
        && (maker.starts_with("QEMU") || (is_hosted && maker.starts_with("Microsoft")));
    let is_meant = std::env::var("SM_RESTORABLE").as_deref() == Ok("1");
    assert!(is_virtual && is_meant, "not a computer to be set back");
}

/// What the person sees on Windows key + V, as Windows has it.
pub fn history() -> Vec<String> {
    let ask = "[Console]::OutputEncoding = [Text.Encoding]::UTF8
        Add-Type -AssemblyName System.Runtime.WindowsRuntime
        $board = [Windows.ApplicationModel.DataTransfer.Clipboard,Windows.ApplicationModel.DataTransfer,ContentType=WindowsRuntime]
        $all = [System.WindowsRuntimeSystemExtensions].GetMethods()
        $wait = @($all | ? { $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and
            $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' })[0]
        function Wait-For($of, $what) {
            $task = $wait.MakeGenericMethod($what).Invoke($null, @($of)); $task.Wait(); $task.Result }
        if (-not $board::IsHistoryEnabled()) { throw 'there is no history' }
        $said = Wait-For ($board::GetHistoryItemsAsync()) ([Windows.ApplicationModel.DataTransfer.ClipboardHistoryItemsResult,Windows.ApplicationModel.DataTransfer,ContentType=WindowsRuntime])
        if ($said.Status -ne 'Success') { throw $said.Status }
        $text = [Windows.ApplicationModel.DataTransfer.StandardDataFormats,Windows.ApplicationModel.DataTransfer,ContentType=WindowsRuntime]::Text
        foreach ($item in $said.Items) {
            if ($item.Content.Contains($text)) { Wait-For ($item.Content.GetTextAsync()) ([string]) } }";
    let done = std::process::Command::new("powershell")
        .args(["-NoProfile", "-STA", "-Command", ask])
        .output()
        .unwrap();
    // What was read until then may be anything the person has copied, and is not told.
    let why = String::from_utf8_lossy(&done.stderr);
    let why: String = why
        .lines()
        .next()
        .unwrap_or_default()
        .chars()
        .take(200)
        .collect();
    let is_done = done.status.success() && done.stderr.is_empty();
    assert!(is_done, "{}: {why}", done.status);
    let said = String::from_utf8_lossy(&done.stdout).into_owned();
    said.lines().map(str::to_owned).collect()
}

/// A folder of the test's own, with the data in one and the wishes (src/trial.rs) in the other.
pub struct Place(PathBuf);

impl Place {
    pub fn new(name: &str) -> Place {
        let name = format!("system-monitor-{}-{name}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(path.join("wishes")).unwrap();
        let place = Place(path);
        place.wish("behind");
        place
    }

    /// One that is there for the next test too, with what is in it already.
    pub fn that_stays(path: PathBuf) -> Place {
        std::fs::create_dir_all(path.join("wishes")).unwrap();
        std::fs::write(path.join("stays"), "").unwrap();
        let place = Place(path);
        place.wish("behind");
        place
    }

    pub fn data(&self, name: &str) -> PathBuf {
        self.folder().join(name)
    }

    /// Of the data. `SM_DATA` puts those of all places on another disk than what only a test has.
    fn folder(&self) -> PathBuf {
        let own = self.0.file_name().unwrap();
        let other = std::env::var_os("SM_DATA").map(|data| PathBuf::from(data).join(own));
        other.unwrap_or_else(|| self.0.join("data"))
    }

    /// What stands for the places Windows starts programs from.
    pub fn startup(&self) -> PathBuf {
        self.0.join("startup")
    }

    /// From now on it is about what this computer starts itself.
    pub fn takes_windows_own(&self) {
        only_where_it_can_be_set_back();
        std::fs::write(self.0.join("of-windows"), "").unwrap();
    }

    pub fn put(&self, name: &str, bytes: &[u8]) {
        std::fs::create_dir_all(self.folder()).unwrap();
        std::fs::write(self.data(name), bytes).unwrap();
    }

    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        std::fs::read(self.data(name)).ok()
    }

    pub fn names(&self) -> Vec<String> {
        let all = std::fs::read_dir(self.folder()).unwrap();
        all.map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect()
    }

    /// All that is kept, in the folders below as well.
    pub fn all_files(&self) -> Vec<PathBuf> {
        let mut folders = vec![self.folder()];
        let mut all = Vec::new();
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                match path.is_dir() {
                    true => folders.push(path),
                    false => all.push(path),
                }
            }
        }
        all
    }

    pub fn wish(&self, name: &str) {
        self.wish_with(name, "");
    }

    pub fn wish_with(&self, name: &str, words: &str) {
        std::fs::write(self.0.join("wishes").join(name), words).unwrap();
    }

    pub fn unwish(&self, name: &str) {
        std::fs::remove_file(self.0.join("wishes").join(name)).unwrap();
    }

    /// The lines it said under that name.
    pub fn said(&self, name: &str) -> Vec<String> {
        let all = std::fs::read_to_string(self.0.join("wishes").join(name)).unwrap_or_default();
        all.lines().map(str::to_owned).collect()
    }

    /// What it said under that name from there on, and where that ends. The whole can be long.
    pub fn said_from(&self, name: &str, from: u64) -> (Vec<String>, u64) {
        let mut all = Vec::new();
        if let Ok(mut file) = std::fs::File::open(self.0.join("wishes").join(name)) {
            file.seek(SeekFrom::Start(from)).unwrap();
            file.read_to_end(&mut all).unwrap();
        }
        let lines = String::from_utf8_lossy(&all);
        let lines = lines.lines().map(str::to_owned).collect();
        (lines, from + all.len() as u64)
    }

    /// One start, without waiting for its window.
    pub fn launch(&self, exe: &Path) -> Run {
        self.launch_with(exe, None)
    }

    /// Under a FinalTools that can keep it running without a window, and does so or not.
    pub fn launch_with(&self, exe: &Path, stays: Option<bool>) -> Run {
        // The process takes them from this one, and tests run beside each other.
        static ENVIRONMENT: Mutex<()> = Mutex::new(());
        let _held = ENVIRONMENT.lock().unwrap_or_else(|e| e.into_inner());
        // The words are in the language they are first asked for in, which is not to be the one of another test's wish.
        let _ = system_monitor::words::NAME.text();
        let _data = Variable::set("SYSTEM_MONITOR_DATA", &self.folder());
        let _trial = Variable::set("SYSTEM_MONITOR_TRIAL", &self.0.join("wishes"));
        // Never what this computer starts at sign-in.
        let startup = self.startup();
        std::fs::create_dir_all(&startup).unwrap();
        // Or, where that can be put back, what it does start.
        let of_windows = self.0.join("of-windows").exists();
        let startup = match of_windows {
            true => {
                only_where_it_can_be_set_back();
                PathBuf::from("windows")
            }
            false => startup,
        };
        let _startup = Variable::set("SYSTEM_MONITOR_STARTUP", &startup);
        let mut run = match stays {
            Some(stays) => Run::start_with_stays(exe, stays, |_| ()),
            None => Run::start(exe, |_| ()),
        };
        // It begins in Chinese. `FT_PLUGIN_LANGUAGE=en` is for the test, which looks for what the window says.
        if lang::current() != lang::Lang::Zh {
            run.tell(|h| h.language(lang::tag()));
        }
        run
    }

    pub fn open(&self, exe: &Path) -> Person {
        let mut run = self.launch(exe);
        run.tell(|h| h.open(Some(Record::Empty)));
        Person::at(run)
    }
}

/// As it was again when this is dropped.
struct Variable(&'static str, Option<std::ffi::OsString>);

impl Variable {
    fn set(name: &'static str, to: &Path) -> Variable {
        let was = std::env::var_os(name);
        std::env::set_var(name, to);
        Variable(name, was)
    }
}

impl Drop for Variable {
    fn drop(&mut self) {
        match self.1.take() {
            Some(was) => std::env::set_var(self.0, was),
            None => std::env::remove_var(self.0),
        }
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        if self.0.join("stays").exists() {
            return;
        }
        for _ in 0..50 {
            if std::fs::remove_dir_all(&self.0).is_ok() {
                return;
            }
            pause(20);
        }
    }
}

#[implement(IUIAutomationEventHandler)]
struct Hears(Arc<Mutex<Vec<String>>>);

impl IUIAutomationEventHandler_Impl for Hears_Impl {
    fn HandleAutomationEvent(
        &self,
        sender: windows_core::Ref<'_, IUIAutomationElement>,
        _: UIA_EVENT_ID,
    ) -> windows_core::Result<()> {
        // SAFETY: a call on an element given to this handler.
        let name = sender
            .as_ref()
            .and_then(|s| unsafe { s.CurrentName().ok() });
        self.0.lock().unwrap().push(text(name));
        Ok(())
    }
}

/// Whose name or place was told to have changed.
#[derive(Clone, Debug)]
pub struct Told {
    pub kind: UIA_CONTROLTYPE_ID,
    pub name: String,
}

#[implement(IUIAutomationPropertyChangedEventHandler)]
struct Renamed(Arc<Mutex<Vec<Told>>>);

impl IUIAutomationPropertyChangedEventHandler_Impl for Renamed_Impl {
    fn HandlePropertyChangedEvent(
        &self,
        sender: windows::core::Ref<IUIAutomationElement>,
        _: UIA_PROPERTY_ID,
        _: &VARIANT,
    ) -> windows::core::Result<()> {
        let of = sender.ok()?;
        // SAFETY: calls by value.
        let (kind, name) = unsafe { (of.CurrentControlType()?, of.CurrentName().ok()) };
        let name = text(name);
        self.0.lock().unwrap().push(Told { kind, name });
        Ok(())
    }
}

fn text(of: Option<BSTR>) -> String {
    of.map_or_else(String::new, |b| String::from_utf16_lossy(&b))
}

fn letters(of: &VARIANT) -> String {
    // SAFETY: what is in it is read as what it says it is.
    unsafe {
        let of = &of.Anonymous.Anonymous;
        match of.vt == VT_BSTR {
            true => String::from_utf16_lossy(&of.Anonymous.bstrVal),
            false => String::new(),
        }
    }
}

/// One thing in the window, as it is read out.
#[derive(Clone, Debug, PartialEq)]
pub struct Thing {
    pub kind: UIA_CONTROLTYPE_ID,
    pub name: String,
    pub about: String,
    pub value: String,
    pub chosen: Option<bool>,
    /// Whether what is under it is shown, if there is any.
    pub open: Option<bool>,
    /// Which one it is, and of how many. 0 is neither.
    pub place: (i32, i32),
    pub focused: bool,
}

#[link(name = "dwmapi")]
extern "system" {
    fn DwmFlush() -> i32;
}

pub struct Person {
    run: Option<Run>,
    /// The one FinalTools started, and the one that has the window. They are the same as the plug-in is removed.
    pub resident: u32,
    pub pid: u32,
    pub window: HWND,
    process: HANDLE,
    other: HANDLE,
    ui: IUIAutomation,
    heard: Arc<Mutex<Vec<String>>>,
}

/// Every call is one into COM or Windows with arguments that outlive it. A handle of a window or an element that is gone
/// gives an error.
impl Person {
    pub fn at(run: Run) -> Person {
        // With the screen off Windows draws four times a second, and nothing is seen in time. This keeps it on until the test has
        // ended, but does not turn it on.
        // SAFETY: a call by value.
        unsafe {
            SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED)
        };
        let resident = run.pid();
        let window = until("window", LONG, || windows(resident).first().copied());
        let pid = process_of(window);
        // SAFETY: as above.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let ui: IUIAutomation =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).unwrap();
            let rights =
                PROCESS_SYNCHRONIZE | PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION;
            let process = OpenProcess(rights, false, pid).unwrap();
            let other = OpenProcess(rights, false, resident).unwrap();
            let heard = Arc::new(Mutex::new(Vec::new()));
            let handler: IUIAutomationEventHandler = Hears(heard.clone()).into();
            let root = until("root", LONG, || ui.ElementFromHandle(window).ok());
            let event = UIA_LiveRegionChangedEventId;
            ui.AddAutomationEventHandler(event, &root, TreeScope_Subtree, None, &handler)
                .unwrap();
            let person = Person {
                run: Some(run),
                resident,
                pid,
                window,
                process,
                other,
                ui,
                heard,
            };
            // What there is to be read is made when somebody first asks.
            until("page", LONG, || (person.things().len() > 5).then_some(()));
            person
        }
    }

    /// From now on a press does not bring the window to the front first. On a desktop nobody is at, Windows waits two
    /// seconds for that each time. What is about where the keyboard is needs it.
    pub fn stays_back(&self) {
        // SAFETY: as above.
        unsafe {
            let ui: IUIAutomation2 = self.ui.cast().unwrap();
            ui.SetAutoSetFocus(false).unwrap();
        }
    }

    /// All there is, in order. That nothing can be learned of the window is not that there is nothing: then it is asked
    /// again, and in the end that is a failure.
    pub fn things(&self) -> Vec<Thing> {
        self.reads(|all| all.iter().map(Self::thing).collect())
    }

    fn reads<T>(&self, of: impl Fn(&[IUIAutomationElement]) -> windows_core::Result<T>) -> T {
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            match self.elements().and_then(|all| of(&all)) {
                Ok(read) => return read,
                Err(e) => assert!(
                    self.is_there() && Instant::now() < end,
                    "the window cannot be read: {e}, {}",
                    self.end()
                ),
            }
            pause(20);
        }
    }

    /// With all that is asked of them later: one by one that would take so long that the list has others by then.
    fn elements(&self) -> windows_core::Result<Vec<IUIAutomationElement>> {
        // SAFETY: as above.
        unsafe {
            let root = self.ui.ElementFromHandle(self.window)?;
            let with = self.ui.CreateCacheRequest()?;
            for of in [
                UIA_ControlTypePropertyId,
                UIA_NamePropertyId,
                UIA_FullDescriptionPropertyId,
                UIA_IsKeyboardFocusablePropertyId,
                UIA_ValueValuePropertyId,
                UIA_IsValuePatternAvailablePropertyId,
                UIA_SelectionItemIsSelectedPropertyId,
                UIA_IsSelectionItemPatternAvailablePropertyId,
                UIA_ExpandCollapseExpandCollapseStatePropertyId,
                UIA_IsExpandCollapsePatternAvailablePropertyId,
                UIA_PositionInSetPropertyId,
                UIA_SizeOfSetPropertyId,
            ] {
                with.AddProperty(of)?;
            }
            let any = self.ui.ControlViewCondition()?;
            let all = root.FindAllBuildCache(TreeScope_Descendants, &any, &with)?;
            // There is a title bar at least.
            let count = all.Length()?;
            if count == 0 {
                return Err(windows_core::Error::new(E_FAIL, self.instead(&root)));
            }
            (0..count).map(|n| all.GetElement(n)).collect()
        }
    }

    /// What there is to say of a window in which nothing is found: whether it answers at all, and who does for it.
    fn instead(&self, root: &IUIAutomationElement) -> String {
        // SAFETY: as above.
        unsafe {
            let (began, mut said) = (Instant::now(), 0);
            let (none, how) = ((WPARAM(0), LPARAM(0)), SMTO_ABORTIFHUNG);
            let answers = SendMessageTimeoutW(
                self.window,
                WM_NULL,
                none.0,
                none.1,
                how,
                1000,
                Some(&mut said),
            );
            let from = root.CurrentProviderDescription().map(|d| text(Some(d)));
            format!(
                "nothing in it, answers {} after {:?}, seen {}, hung {}, from {from:?}",
                answers.0 != 0,
                began.elapsed(),
                IsWindowVisible(self.window).as_bool(),
                IsHungAppWindow(self.window).as_bool(),
            )
        }
    }

    fn thing(e: &IUIAutomationElement) -> windows_core::Result<Thing> {
        // SAFETY: as above.
        unsafe {
            let flag = |of, has| -> windows_core::Result<Option<VARIANT>> {
                let has = bool::try_from(&e.GetCachedPropertyValue(has)?).unwrap_or(false);
                has.then(|| e.GetCachedPropertyValue(of)).transpose()
            };
            let value = flag(
                UIA_ValueValuePropertyId,
                UIA_IsValuePatternAvailablePropertyId,
            )?;
            let chosen = flag(
                UIA_SelectionItemIsSelectedPropertyId,
                UIA_IsSelectionItemPatternAvailablePropertyId,
            )?;
            let open = flag(
                UIA_ExpandCollapseExpandCollapseStatePropertyId,
                UIA_IsExpandCollapsePatternAvailablePropertyId,
            )?;
            let open = open.and_then(|v| i32::try_from(&v).ok());
            let about = e.GetCachedPropertyValue(UIA_FullDescriptionPropertyId)?;
            let number = |of| -> windows_core::Result<i32> {
                Ok(i32::try_from(&e.GetCachedPropertyValue(of)?).unwrap_or(0))
            };
            Ok(Thing {
                kind: e.CachedControlType()?,
                name: text(Some(e.CachedName()?)),
                about: letters(&about),
                value: value.as_ref().map_or_else(String::new, letters),
                chosen: chosen.and_then(|v| bool::try_from(&v).ok()),
                open: open
                    .filter(|o| *o != ExpandCollapseState_LeafNode.0)
                    .map(|o| o == ExpandCollapseState_Expanded.0),
                place: (
                    number(UIA_PositionInSetPropertyId)?,
                    number(UIA_SizeOfSetPropertyId)?,
                ),
                // Never so in what is read together.
                focused: e.CachedIsKeyboardFocusable()?.as_bool()
                    && e.CurrentHasKeyboardFocus().is_ok_and(|f| f.as_bool()),
            })
        }
    }

    pub fn finds(&self, words: &str) -> bool {
        self.things()
            .iter()
            .any(|t| t.name.contains(words) || t.about.contains(words))
    }

    pub fn waits_for(&self, words: &str, limit: Duration) {
        let end = Instant::now() + limit;
        while !self.finds(words) {
            assert!(
                Instant::now() < end,
                "no “{words}” in {limit:?}: {:#?}",
                self.things()
            );
            pause(30);
        }
    }

    /// Such rows are there each time that somebody looks, for so long, and never one that has the other in it. When nothing
    /// was read for a while there are none at first, and the time begins with them.
    pub fn sees_all_the_while(&self, these: &str, never: &str, long: Duration) {
        let limit = Instant::now() + LONG;
        let mut end = None;
        while end.is_none_or(|end| Instant::now() < end) {
            let rows = self.rows();
            for row in &rows {
                assert!(!row.name.contains(never), "{row:?}");
            }
            if rows.iter().any(|row| row.name.contains(these)) {
                end.get_or_insert(Instant::now() + long);
            } else {
                assert!(end.is_none(), "they are not there any more");
                assert!(Instant::now() < limit, "they do not come");
            }
        }
    }

    pub fn waits_without(&self, words: &str, limit: Duration) {
        let end = Instant::now() + limit;
        while self.finds(words) {
            assert!(
                Instant::now() < end,
                "“{words}” is there after {limit:?}: {:#?}",
                self.things()
            );
            pause(30);
        }
    }

    /// Presses what has this name, as a screen reader does.
    pub fn presses(&self, name: &str) {
        let is_there = |name: &str| {
            self.elements().is_ok_and(|all| {
                let there = Self::to_press(&all, name, false);
                there.is_ok_and(|there| there.is_some())
            })
        };
        // These two are within the settings, wherever the window is.
        let is_within = [ABOUT, PRIVACY].iter().any(|w| *w.text() == *name);
        if is_within && !is_there(name) {
            // A window that has just come up may not take it the first time: then it is pressed again, as a person would.
            until(name, LONG, || {
                self.presses_one(&SETTINGS.text(), false);
                let soon = Instant::now() + Duration::from_secs(5);
                while !is_there(name) {
                    if Instant::now() > soon {
                        return None;
                    }
                    pause(50);
                }
                Some(())
            });
        }
        // From them the settings are beside them: what is above all three is chosen already.
        if *name == *SETTINGS.text() && is_there(&GENERAL.text()) {
            return self.presses_one(&GENERAL.text(), false);
        }
        self.presses_one(name, false);
    }

    /// An answer counts only half a second after the question could be seen, which is late where much else begins as well:
    /// then it is given again, as a person would.
    pub fn answers(&self, question: Word, answer: Word) {
        self.waits_for(&question.text(), LONG);
        until("the question is gone", LONG, || {
            pause(1000);
            if !self.finds(&question.text()) {
                return Some(());
            }
            self.presses(&answer.text());
            None
        });
    }

    pub fn presses_last(&self, name: &str) {
        self.presses_one(name, true);
    }

    /// What it is, if it has this name.
    fn kind_of(
        e: &IUIAutomationElement,
        name: &str,
    ) -> windows_core::Result<Option<UIA_CONTROLTYPE_ID>> {
        // SAFETY: as above.
        unsafe {
            let is_it = text(Some(e.CachedName()?)) == name;
            is_it.then(|| e.CachedControlType()).transpose()
        }
    }

    fn can_be_pressed(e: &IUIAutomationElement) -> bool {
        // SAFETY: as above.
        unsafe {
            e.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                .is_ok()
                || e.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                    UIA_SelectionItemPatternId,
                )
                .is_ok()
                || e.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                    UIA_ExpandCollapsePatternId,
                )
                .is_ok()
                || e.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
                    .is_ok()
        }
    }

    fn to_press(
        all: &[IUIAutomationElement],
        name: &str,
        last: bool,
    ) -> windows_core::Result<Option<IUIAutomationElement>> {
        let mut order: Vec<_> = all.iter().collect();
        if last {
            order.reverse();
        }
        for e in order {
            let is_text = [UIA_TextControlTypeId, UIA_HeaderControlTypeId];
            let is_it = Self::kind_of(e, name)?.is_some_and(|k| !is_text.contains(&k));
            if is_it && Self::can_be_pressed(e) {
                return Ok(Some(e.clone()));
            }
        }
        Ok(None)
    }

    fn press(button: &IUIAutomationElement) -> windows_core::Result<()> {
        // SAFETY: as above.
        unsafe {
            let opens: Result<IUIAutomationExpandCollapsePattern, _> =
                button.GetCurrentPatternAs(UIA_ExpandCollapsePatternId);
            if let (Ok(opens), true) = (
                opens,
                button.CurrentControlType()? == UIA_ButtonControlTypeId,
            ) {
                let is_open = opens.CurrentExpandCollapseState()? == ExpandCollapseState_Expanded;
                return if is_open {
                    opens.Collapse()
                } else {
                    opens.Expand()
                };
            }
            if let Ok(turns) =
                button.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
            {
                return turns.Toggle();
            }
            match button.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
                Ok(invoke) => invoke.Invoke(),
                Err(_) => button
                    .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                        UIA_SelectionItemPatternId,
                    )?
                    .Select(),
            }
        }
    }

    /// To choose what is chosen is nothing to Windows, and then the keyboard is brought there.
    fn choose(row: &IUIAutomationElement) -> windows_core::Result<()> {
        // SAFETY: as above.
        unsafe {
            let of = row.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                UIA_SelectionItemPatternId,
            );
            match of.and_then(|of| of.CurrentIsSelected()) {
                Ok(is) if is.as_bool() => row.SetFocus(),
                _ => Self::press(row),
            }
        }
    }

    fn presses_one(&self, name: &str, last: bool) {
        // The page may have been drawn anew between the two, or the button may wait for something for a moment. Then nobody
        // was told, and it is looked for once more.
        const NOT_ENABLED: HRESULT = HRESULT(0x8004_0200_u32 as i32);
        const GONE: HRESULT = HRESULT(0x8004_0201_u32 as i32);
        until(&format!("“{name}” to press"), LONG, || {
            let button = self.reads(|all| Self::to_press(all, name, last))?;
            match Self::press(&button) {
                Ok(()) => Some(()),
                Err(e) if [GONE, NOT_ENABLED].contains(&e.code()) => None,
                Err(e) => panic!("{name}: {e}"),
            }
        });
    }

    /// The row of the page of processes in whose name that is, with a comma after it.
    pub fn row(&self, words: &str) -> Option<Thing> {
        let words = format!("{words}{}", system_monitor::words::AND.text());
        let all = self.things().into_iter();
        let mut rows = all.filter(|t| Self::is_row(t.kind));
        rows.find(|t| t.name.contains(&words))
    }

    fn is_row(kind: UIA_CONTROLTYPE_ID) -> bool {
        [UIA_TreeItemControlTypeId, UIA_ListItemControlTypeId].contains(&kind)
    }

    /// All of them that are drawn.
    pub fn rows(&self) -> Vec<Thing> {
        let all = self.things().into_iter();
        all.filter(|t| Self::is_row(t.kind)).collect()
    }

    /// Chooses that row, as a screen reader does. Its name may be another by the next moment.
    pub fn presses_row(&self, words: &str) {
        self.presses_row_with(words, "");
    }

    /// The one of these that has the other words in it as well.
    pub fn presses_row_with(&self, words: &str, and: &str) {
        let words = format!("{words}{}", system_monitor::words::AND.text());
        until(&format!("row “{words}”"), LONG, || {
            let one = self.reads(|all| {
                for e in all {
                    // SAFETY: as above.
                    let (kind, name) = unsafe { (e.CachedControlType()?, e.CachedName()?) };
                    let name = text(Some(name));
                    if Self::is_row(kind) && name.contains(&words) && name.contains(and) {
                        return Ok(Some(e.clone()));
                    }
                }
                Ok(None)
            });
            one.and_then(|e| Self::choose(&e).ok())
        });
    }

    /// The same without waiting for it, which is all there is where the window has no keyboard.
    pub fn turns_to(&self, name: &str) -> IUIAutomationElement {
        until(&format!("“{name}” to go to"), LONG, || {
            let one = self.reads(|all| {
                for e in all {
                    if Self::kind_of(e, name)?.is_some() {
                        // SAFETY: as above.
                        let can = unsafe { e.CachedIsKeyboardFocusable()? };
                        if can.as_bool() {
                            return Ok(Some(e.clone()));
                        }
                    }
                }
                Ok(None)
            });
            // SAFETY: as above.
            one.and_then(|e| unsafe { e.SetFocus() }.ok().map(|()| e))
        })
    }

    /// Brings the keyboard to what has this name, as a screen reader does.
    pub fn goes_to(&self, name: &str) {
        let one = self.turns_to(name);
        // The window takes it over by itself later. A key before that would go to where the keyboard was.
        let began = Instant::now();
        while !self.keyboard_is_at(&one) {
            let took = began.elapsed();
            assert!(took < LONG, "the keyboard is not at “{name}” in {took:?}");
            pause(5);
        }
        let took = began.elapsed();
        if took > Duration::from_millis(60) {
            println!("the keyboard is at “{name}” after {took:?}");
        }
        pause(60);
    }

    /// Whether it, or something in it, has the keyboard. In a list that is a row.
    fn keyboard_is_at(&self, one: &IUIAutomationElement) -> bool {
        // SAFETY: as above.
        unsafe {
            let has = |e: &IUIAutomationElement| e.CurrentHasKeyboardFocus().map(|f| f.as_bool());
            let below = || {
                let any = self.ui.ControlViewCondition()?;
                let all = one.FindAll(TreeScope_Descendants, &any)?;
                for n in 0..all.Length()? {
                    if has(&all.GetElement(n)?)? {
                        return Ok(true);
                    }
                }
                windows_core::Result::Ok(false)
            };
            has(one).unwrap_or(false) || below().unwrap_or(false)
        }
    }

    /// Where on the screen that is what has this name.
    pub fn place_of(&self, name: &str) -> RECT {
        until(&format!("the place of “{name}”"), LONG, || {
            self.reads(|all| {
                for e in all {
                    if Self::kind_of(e, name)?.is_some() {
                        // SAFETY: as above.
                        return unsafe { e.CurrentBoundingRectangle() }.map(Some);
                    }
                }
                Ok(None)
            })
        })
    }

    /// Letters and numbers alone: each is a key.
    pub fn types(&self, text: &str) {
        for c in text.chars() {
            assert!(c.is_ascii_alphanumeric());
            self.key(c.to_ascii_uppercase() as u16);
        }
    }

    /// Puts that into the field and nothing else. What comes before the keyboard has got there is lost, and then it is done
    /// once more.
    pub fn searches(&self, field: &str, text: &str) {
        until(&format!("“{text}” in “{field}”"), LONG, || {
            self.goes_to(field);
            self.key(0x1b);
            self.types(text);
            let all = self.things();
            let is = all.iter().find(|t| t.name == field)?;
            is.value.eq_ignore_ascii_case(text).then_some(())
        });
    }

    /// Any text, as it comes from the keyboard of another language.
    pub fn writes(&self, text: &str) {
        for unit in text.encode_utf16() {
            self.post(WM_CHAR, unit.into(), 1);
        }
        pause(60);
    }

    /// Once, and it is no matter if the window is gone by then.
    pub fn tries_to_press(&self, name: &str) {
        let all = self.elements().unwrap_or_default();
        if let Ok(Some(button)) = Self::to_press(&all, name, false) {
            let _ = Self::press(&button);
        }
    }

    /// The same button twice, whatever is written on it by then: as somebody does who presses twice in haste.
    ///
    /// How long it was between them at most: each press asks Windows several things first, and on a computer with much to do
    /// that can take longer than any haste.
    pub fn presses_twice(&self, name: &str, between: Duration) -> Duration {
        let all = self.elements().unwrap();
        let button = Self::to_press(&all, name, false).unwrap().unwrap();
        let began = Instant::now();
        Self::press(&button).unwrap();
        std::thread::sleep(between);
        // The button is the same one: only what is written on it is another. While something is done it is not to be pressed,
        // and then nothing comes of it.
        if let Err(e) = Self::press(&button) {
            assert_eq!(e.code().0 as u32, UIA_E_ELEMENTNOTENABLED, "{e}");
        }
        began.elapsed()
    }

    /// A key down and up again, given to this window alone.
    pub fn key(&self, key: u16) {
        self.post(WM_KEYDOWN, key.into(), 1);
        self.post(WM_KEYUP, key.into(), 0xc000_0001_u32 as i32 as isize);
        pause(60);
    }

    /// Whether Windows has the window as the one that is in front and has the keyboard, among those of its program.
    pub fn is_at_the_keyboard(&self) -> String {
        let mut all = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: a place that outlives the call, and says how long it is.
        let asked = unsafe {
            let of = GetWindowThreadProcessId(self.window, None);
            GetGUIThreadInfo(of, &mut all)
        };
        let is = |of: HWND| match of {
            of if of == self.window => "this window",
            of if of.is_invalid() => "none",
            of if is_of_windows(of) => "one of Windows",
            _ => "another",
        };
        format!(
            "active: {}, keyboard: {}, {asked:?}",
            is(all.hwndActive),
            is(all.hwndFocus)
        )
    }

    /// On a desktop nobody is at, Windows sometimes makes no window of a program that has just started the active one, above all when
    /// several start at once. Then no key gets anywhere, and whatever brings the keyboard somewhere waits for two seconds. This
    /// makes the window the active one of its own program, and takes nothing from what somebody works with.
    pub fn is_the_active_one(&self) {
        // SAFETY: calls by value; the two threads are only together for that long.
        unsafe {
            let of = GetWindowThreadProcessId(self.window, None);
            let mut all = GUITHREADINFO {
                cbSize: size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            GetGUIThreadInfo(of, &mut all).unwrap();
            if !all.hwndActive.is_invalid() {
                return;
            }
            let own = GetCurrentThreadId();
            AttachThreadInput(own, of, true).unwrap();
            let _ = SetActiveWindow(self.window);
            let _ = SetFocus(Some(self.window));
            AttachThreadInput(own, of, false).unwrap();
        }
        pause(100);
        println!("made the active one: {}", self.is_at_the_keyboard());
    }

    /// Tells the window that it is in front, as Windows does. While somebody is at this computer no other window comes there by
    /// itself, and one that is not has nothing in it that the keyboard is at.
    pub fn has_the_keyboard(&self) {
        self.post(WM_ACTIVATE, WA_ACTIVE as usize, 0);
        self.post(WM_SETFOCUS, 0, 0);
        pause(100);
    }

    pub fn waits_at(&self, name: &str) {
        let end = Instant::now() + LONG;
        loop {
            let things = self.things();
            if things.iter().any(|t| t.focused && t.name == name) {
                return;
            }
            assert!(Instant::now() < end, "not at “{name}”: {things:#?}");
            pause(20);
        }
    }

    pub fn post(&self, message: u32, w: usize, l: isize) {
        // SAFETY: a message without pointers.
        unsafe { PostMessageW(Some(self.window), message, WPARAM(w), LPARAM(l)).unwrap() };
    }

    /// From now on, what the kind is of each whose name or place is said to have changed: some screen readers read all of
    /// what the keyboard is at out again then.
    pub fn renamed(&self) -> Arc<Mutex<Vec<Told>>> {
        let all = Arc::new(Mutex::new(Vec::new()));
        let handler: IUIAutomationPropertyChangedEventHandler = Renamed(all.clone()).into();
        // SAFETY: as above.
        unsafe {
            let root = self.ui.ElementFromHandle(self.window).unwrap();
            let of = [
                UIA_NamePropertyId,
                UIA_PositionInSetPropertyId,
                UIA_SizeOfSetPropertyId,
                UIA_LevelPropertyId,
            ];
            self.ui
                .AddPropertyChangedEventHandlerNativeArray(
                    &root,
                    TreeScope_Subtree,
                    None,
                    &handler,
                    &of,
                )
                .unwrap();
        }
        all
    }

    /// What was read out by itself since it was last asked.
    pub fn hears(&self) -> String {
        std::mem::take(&mut *self.heard.lock().unwrap()).join("\n")
    }

    pub fn waits_to_hear(&self, words: &str, limit: Duration) {
        let mut all = String::new();
        let end = Instant::now() + limit;
        while !all.contains(words) {
            assert!(
                Instant::now() < end,
                "“{words}” is not read out in {limit:?}, but {all:?}: {:#?}",
                self.things()
            );
            pause(30);
            all.push_str(&self.hears());
        }
    }

    /// Where the keyboard is, what is chosen and what there is, for a test that has failed: it says only what did not come.
    /// Nothing here fails.
    fn tells(&self) -> String {
        let since = Instant::now();
        // SAFETY: it only waits for Windows to draw.
        (0..4).for_each(|_| _ = unsafe { DwmFlush() });
        let frame = since.elapsed() / 4;
        let (end, at) = (self.end(), self.is_at_the_keyboard());
        let mut all = format!("{end}, {at}, Windows draws every {frame:?}");
        let since = Instant::now();
        let things = self.elements().unwrap_or_default();
        let things: Vec<Thing> = things.iter().flat_map(Self::thing).collect();
        all += &format!(", {} things read in {:?}", things.len(), since.elapsed());
        // The rows of a list are many, and say nothing of what went wrong.
        let names = things.iter().filter(|t| !Self::is_row(t.kind));
        let names: Vec<&str> = names
            .map(|t| &*t.name)
            .filter(|n| !n.is_empty())
            .take(80)
            .collect();
        all += &format!("\n  {names:?}");
        for (n, thing) in things.iter().enumerate() {
            let is_chosen = thing.chosen == Some(true);
            if thing.focused || is_chosen {
                let (focused, name) = (thing.focused, &thing.name);
                all += &format!("\n  {n}: focused {focused}, chosen {is_chosen}, {name:?}");
            }
        }
        all
    }

    /// Whether the process is there, and what it said as it ended.
    fn end(&self) -> String {
        let mut code = 0;
        // SAFETY: the handle lives, and has the right for it.
        let _ = unsafe { GetExitCodeProcess(self.process, &mut code) };
        match self.is_there() {
            true => "the process is there".to_owned(),
            false => format!("the process has ended with {code:#x}"),
        }
    }

    pub fn is_there(&self) -> bool {
        // SAFETY: the handle lives.
        unsafe { WaitForSingleObject(self.process, 0) == WAIT_TIMEOUT }
    }

    /// Answers whether the window reacts, by a message that is waited for.
    pub fn reacts_within(&self, limit: u32) -> bool {
        let since = Instant::now();
        // Longer than is allowed: how much too long it was is told, and whether it came back at all.
        // SAFETY: a message that changes nothing.
        let answered = unsafe {
            SendMessageTimeoutW(
                self.window,
                WM_NULL,
                WPARAM(0),
                LPARAM(0),
                SMTO_BLOCK,
                limit.max(10_000),
                None,
            )
            .0 != 0
        };
        let took = since.elapsed();
        let is_so = answered && took <= Duration::from_millis(limit.into());
        if !is_so {
            println!("the window took {took:?} of {limit} ms, answered: {answered}");
        }
        is_so
    }

    /// Does that, and the window answers within so many milliseconds all the while.
    pub fn reacts_during<T>(&self, limit: u32, act: impl FnOnce() -> T) -> T {
        /// Also when what is done breaks down: nobody waits for this for ever.
        struct Done<'a>(&'a AtomicBool);
        impl Drop for Done<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Relaxed);
            }
        }
        let window = self.window.0 as usize;
        let is_done = AtomicBool::new(false);
        let (to, asked) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            let is_done = &is_done;
            let asks = scope.spawn(move || {
                let mut first = Some(to);
                let mut slowest = Duration::ZERO;
                loop {
                    // It is asked once more after that, too.
                    let is_last = is_done.load(Ordering::Relaxed);
                    let began = Instant::now();
                    let window = HWND(window as *mut _);
                    let (none, block) = ((WPARAM(0), LPARAM(0)), SMTO_BLOCK);
                    // SAFETY: a message that changes nothing. When the window is gone it fails.
                    let said = unsafe {
                        SendMessageTimeoutW(window, WM_NULL, none.0, none.1, block, limit, None)
                    };
                    slowest = slowest.max(began.elapsed());
                    if said.0 == 0 {
                        return Err(slowest);
                    }
                    if is_last {
                        return Ok(slowest);
                    }
                    let _ = first.take().map(|to| to.send(()));
                    pause(5);
                }
            });
            // Not before it is asked all the while. If it did not answer even now, that is told below.
            let _ = asked.recv();
            let done = {
                let _done = Done(is_done);
                act()
            };
            let slowest = asks.join().unwrap();
            println!("the slowest answer: {slowest:?}");
            assert!(slowest.is_ok(), "it did not answer in {limit} ms");
            done
        })
    }

    pub fn run(&mut self) -> &mut Run {
        self.run.as_mut().unwrap()
    }

    /// Ended from outside, from one moment to the next.
    pub fn killed(self) {
        self.killed_during(Duration::ZERO, |_| ());
    }

    /// Ended by force after that time, whatever it is at because of what the person does meanwhile.
    pub fn killed_during(mut self, after: Duration, does: impl FnOnce(&Person)) {
        hurry(self.pid);
        let process = self.process.0 as usize;
        // The thread ends in here whatever becomes of the other, so it never has the number of a handle that is closed.
        std::thread::scope(|scope| {
            scope.spawn(move || {
                std::thread::sleep(after);
                // SAFETY: the handle has the right for it, and lives until this thread is done.
                unsafe { TerminateProcess(HANDLE(process as *mut _), 9).unwrap() };
            });
            does(&self);
        });
        // SAFETY: the handle lives and has the right for it.
        unsafe {
            // Nothing is asked of how long that takes.
            assert_eq!(WaitForSingleObject(self.process, 60_000), WAIT_OBJECT_0);
        }
        self.has_ended();
        drop(self.run.take());
    }

    /// Without its window the other process ends as well, where the person has not chosen that it stays.
    fn has_ended(&self) {
        // SAFETY: the handle lives.
        let gone = unsafe { WaitForSingleObject(self.other, 20_000) } == WAIT_OBJECT_0;
        assert!(gone, "the program is there without a window");
    }

    /// Of one whose window is gone already.
    pub fn takes_run(mut self) -> Run {
        self.run.take().unwrap()
    }

    /// The person closes the window of one that stays.
    pub fn leaves(mut self) -> Run {
        hurry(self.pid);
        self.post(WM_CLOSE, 0, 0);
        // SAFETY: the handle lives.
        let gone = unsafe { WaitForSingleObject(self.process, 20_000) } == WAIT_OBJECT_0;
        assert!(gone, "it does not close: {:#?}", self.things());
        self.run.take().unwrap()
    }

    /// The person closes it: how long until both processes are gone.
    pub fn closes(mut self) -> Duration {
        hurry(self.pid);
        let began = Instant::now();
        self.post(WM_CLOSE, 0, 0);
        // SAFETY: the handle lives.
        let gone = unsafe { WaitForSingleObject(self.process, 20_000) } == WAIT_OBJECT_0;
        assert!(gone, "it does not close: {:#?}", self.things());
        self.has_ended();
        let took = began.elapsed();
        drop(self.run.take());
        took
    }

    pub fn quits(mut self) {
        hurry(self.pid);
        self.run.take().unwrap().quit();
        // It has nothing left to do, but Windows may take long to clear it away while the computer has much to do.
        // SAFETY: the handle lives.
        let gone = unsafe { WaitForSingleObject(self.process, 60_000) } == WAIT_OBJECT_0;
        assert!(gone, "the window is there without the program");
    }
}

impl Drop for Person {
    fn drop(&mut self) {
        if std::thread::panicking() {
            // Not with `println!`: a second panic here, as nobody reads it any more, would end all the tests.
            let _ = writeln!(std::io::stdout().lock(), "\n{}", self.tells());
        }
        // SAFETY: closed once.
        unsafe {
            let _ = CloseHandle(self.process);
            let _ = CloseHandle(self.other);
        }
    }
}
