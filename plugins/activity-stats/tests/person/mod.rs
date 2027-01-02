//! Somebody at the window of a process that FinalTools' own host runs: what a screen reader is told, what it presses, and
//! what is in the files meanwhile. The process without a window is in [`unseen`].
#![allow(dead_code)]

pub mod unseen;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use activity_stats::words::Word;
use ft_plugin_run::Run;
use windows::core::{implement, w, Interface, BOOL, BSTR, HRESULT, HSTRING};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::System::Com::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::LibraryLoader::LoadLibraryW;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::Variant::{VARIANT, VT_BSTR};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const LONG: Duration = Duration::from_secs(20);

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

/// Nothing is sent or asked for without any of these (AS-SAFE-10).
pub const NETWORK: [&str; 7] = [
    "ws2_32", "mswsock", "winhttp", "wininet", "urlmon", "dnsapi", "iphlpapi",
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

/// A folder that nobody else has, to be removed with all that is in it.
pub fn new_folder(name: &str) -> PathBuf {
    let of = |n: u32| format!("activity-stats-{}-{name}-{n}", std::process::id());
    (0..100)
        .map(|n| std::env::temp_dir().join(of(n)))
        .find(|path| match std::fs::create_dir(path) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => false,
            made => made.is_ok() || panic!("{made:?}"),
        })
        .expect("a name that is free")
}

pub fn pause(milliseconds: u64) {
    std::thread::sleep(Duration::from_millis(milliseconds));
}

/// The process of the window, if that one runs which FinalTools started: the same program once more. There is never another.
pub fn window_process(resident: u32) -> Option<u32> {
    let all = window_processes(resident);
    assert!(all.len() <= 1, "{all:?}");
    all.first().copied()
}

pub fn window_processes(resident: u32) -> Vec<u32> {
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
        let Some(own) = own.map(name) else {
            return Vec::new();
        };
        let found = below.into_iter().filter(|(_, of)| name(*of) == own);
        found.map(|(pid, _)| pid).collect()
    }
}

/// The windows of a process, and of the one it has for them, that can be seen: a minimized one too.
pub fn windows(pid: u32) -> Vec<HWND> {
    let mut all = windows_of(pid);
    all.extend(window_processes(pid).into_iter().flat_map(windows_of));
    all
}

/// What a message box says.
pub fn message_of(window: HWND) -> String {
    // The number that Windows gives the text of each.
    const TEXT: i32 = 0xffff;
    let mut text = vec![0; 4096];
    let (long, to) = (WPARAM(text.len()), LPARAM(text.as_mut_ptr() as isize));
    // SAFETY: the place is as long as said and outlives the call.
    let long = unsafe {
        let it = GetDlgItem(Some(window), TEXT).unwrap();
        SendMessageW(it, WM_GETTEXT, Some(long), Some(to)).0 as usize
    };
    String::from_utf16_lossy(&text[..long])
}

/// Whether it is the one of these words, up to what is put into them.
pub fn is_message_of(window: HWND, words: Word) -> bool {
    let words = words.text();
    message_of(window).starts_with(words.split("{}").next().unwrap())
}

/// Whether the process is there. That nobody can say is not that it has ended.
pub fn runs(process: HANDLE) -> bool {
    // SAFETY: a handle that is none gives an error.
    match unsafe { WaitForSingleObject(process, 0) } {
        WAIT_TIMEOUT => true,
        WAIT_OBJECT_0 => false,
        other => panic!("{other:?}: {}", std::io::Error::last_os_error()),
    }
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
        let class = w!("FinalTools.ActivityStats.Resident");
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

/// A picture of the window, whatever is in front of it: a BMP.
pub fn picture(window: HWND, to: &Path) {
    // SAFETY: the surfaces and the picture are let go once, after the last call with them; the places outlive the calls.
    unsafe {
        let mut area = RECT::default();
        GetWindowRect(window, &mut area).unwrap();
        let (wide, high) = (area.right - area.left, area.bottom - area.top);
        let screen = GetDC(None);
        let surface = CreateCompatibleDC(Some(screen));
        let map = CreateCompatibleBitmap(screen, wide, high);
        let before = SelectObject(surface, map.into());
        // With what the graphics card has drawn.
        PrintWindow(window, surface, PRINT_WINDOW_FLAGS(2)).unwrap();
        SelectObject(surface, before);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: wide,
                biHeight: -high,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = vec![0u8; (wide * high * 4) as usize];
        let into = Some(bits.as_mut_ptr().cast());
        GetDIBits(screen, map, 0, high as u32, into, &mut info, DIB_RGB_COLORS);
        let _ = DeleteObject(map.into());
        let _ = DeleteDC(surface);
        ReleaseDC(None, screen);
        let mut all = b"BM".to_vec();
        all.extend((54 + bits.len() as u32).to_le_bytes());
        all.extend([0; 4]);
        all.extend(54u32.to_le_bytes());
        for n in [
            40,
            wide as u32,
            (-high) as u32,
            1 | 32 << 16,
            0,
            0,
            0,
            0,
            0,
            0,
        ] {
            all.extend(n.to_le_bytes());
        }
        all.extend(bits);
        std::fs::write(to, all).unwrap();
    }
}

/// A folder of the test's own, with the data in one and the wishes (src/trial.rs) in the other.
pub struct Place(PathBuf);

impl Place {
    pub fn new(name: &str) -> Place {
        let path = new_folder(name);
        std::fs::create_dir(path.join("wishes")).unwrap();
        let place = Place(path);
        if place.beside_data() != place.0 {
            // Not one that somebody else has there: all that is in it goes with this.
            if let Err(e) = std::fs::create_dir(place.beside_data()) {
                let beside = place.beside_data();
                let _ = std::fs::remove_dir_all(&place.0);
                std::mem::forget(place);
                panic!("{}: {e}", beside.display());
            }
        }
        place.wish("behind");
        // SAFETY: the text is written here.
        if unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.is_err() {
            place.wish("icon-there");
        }
        place
    }

    pub fn data(&self, name: &str) -> PathBuf {
        self.folder().join(name)
    }

    pub fn folder(&self) -> PathBuf {
        self.beside_data().join("data")
    }

    /// On another disk where `AS_SMALL` says so.
    fn beside_data(&self) -> PathBuf {
        match std::env::var_os("AS_SMALL") {
            Some(small) => PathBuf::from(small).join(self.0.file_name().unwrap()),
            None => self.0.clone(),
        }
    }

    /// As if the plug-in was removed and installed again.
    pub fn is_installed_anew(&self) {
        let _ = std::fs::remove_file(self.beside_data().join("installed.txt"));
    }

    /// As if the person had said that before.
    pub fn has_agreed(&self, state: &str) {
        let told = r#""told_staying":true,"asked_to_stay":true"#;
        let consent = format!(r#"{{"version":1,"state":"{state}",{told}}}"#);
        self.put("state.json", consent.as_bytes());
        std::fs::write(self.beside_data().join("installed.txt"), "").unwrap();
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
        // All of it at once: it is looked for all the while.
        let new = self.0.join(format!("{name}.new"));
        std::fs::write(&new, words).unwrap();
        std::fs::rename(new, self.0.join("wishes").join(name)).unwrap();
    }

    pub fn unwish(&self, name: &str) {
        std::fs::remove_file(self.0.join("wishes").join(name)).unwrap();
    }

    /// The lines it said under that name.
    pub fn said(&self, name: &str) -> Vec<String> {
        let all = std::fs::read_to_string(self.0.join("wishes").join(name)).unwrap_or_default();
        all.lines().map(str::to_owned).collect()
    }

    /// One start, without waiting for its window. `stays` is whether FinalTools keeps it running without one, or cannot.
    pub fn launch(&self, exe: &Path, stays: Option<bool>) -> Run {
        // The process takes them from this one, and tests run beside each other.
        static ENVIRONMENT: Mutex<()> = Mutex::new(());
        let _held = ENVIRONMENT.lock().unwrap_or_else(|e| e.into_inner());
        let _data = Variable::set("ACTIVITY_STATS_DATA", &self.folder());
        let _trial = Variable::set("ACTIVITY_STATS_TRIAL", &self.0.join("wishes"));
        match stays {
            Some(stays) => Run::start_with_stays(exe, stays, |_| ()),
            None => Run::start(exe, |_| ()),
        }
    }

    /// The process of the window without the other one.
    pub fn launch_window(&self, exe: &Path) -> std::process::Child {
        std::process::Command::new(exe)
            .arg(activity_stats::between::WINDOW)
            .env("ACTIVITY_STATS_DATA", self.folder())
            .env("ACTIVITY_STATS_TRIAL", self.0.join("wishes"))
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap()
    }

    pub fn open(&self, exe: &Path, stays: Option<bool>) -> Person {
        let mut run = self.launch(exe, stays);
        run.tell(|h| h.open(None));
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
        let _ = std::fs::remove_dir_all(self.beside_data());
        for _ in 0..50 {
            if !self.0.exists() || std::fs::remove_dir_all(&self.0).is_ok() {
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
        let resident = run.pid();
        let window = until("window", LONG, || windows(resident).first().copied());
        let person = Person::beside(run, window);
        // What there is to be read is made when somebody first asks.
        until("page", LONG, || (person.things().len() > 5).then_some(()));
        person
    }

    /// At that window of its.
    pub fn beside(run: Run, window: HWND) -> Person {
        let resident = run.pid();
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
            // On a desktop nobody is at, Windows waits two seconds each time for the window to come to the front.
            let quick: IUIAutomation2 = ui.cast().unwrap();
            quick.SetAutoSetFocus(false).unwrap();
            ui.AddAutomationEventHandler(event, &root, TreeScope_Subtree, None, &handler)
                .unwrap();
            Person {
                run: Some(run),
                resident,
                pid,
                window,
                process,
                other,
                ui,
                heard,
            }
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
                UIA_IsInvokePatternAvailablePropertyId,
                UIA_IsSelectionItemPatternAvailablePropertyId,
                UIA_IsTogglePatternAvailablePropertyId,
            ] {
                with.AddProperty(of)?;
            }
            let any = self.ui.ControlViewCondition()?;
            let all = root.FindAllBuildCache(TreeScope_Descendants, &any, &with)?;
            // There is a title bar at least.
            let count = all.Length()?;
            if count == 0 {
                return Err(E_FAIL.into());
            }
            (0..count).map(|n| all.GetElement(n)).collect()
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
            let about = e.GetCachedPropertyValue(UIA_FullDescriptionPropertyId)?;
            Ok(Thing {
                kind: e.CachedControlType()?,
                name: text(Some(e.CachedName()?)),
                about: letters(&about),
                value: value.as_ref().map_or_else(String::new, letters),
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

    /// Presses what has this name, as a screen reader does: the last of them, which is that of a question where there is one.
    pub fn presses(&self, word: Word) {
        self.presses_one(&word.text());
    }

    /// An answer counts only half a second after the question could be seen, which is late where much else begins as well:
    /// then it is given again, as a person would.
    pub fn answers(&self, question: Word, answer: Word) {
        self.waits_for(&question.text(), LONG);
        until("the question is gone", LONG, || {
            pause(700);
            if !self.finds(&question.text()) {
                return Some(());
            }
            self.presses(answer);
            None
        });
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

    /// By what was asked with all the rest: that it cannot be asked now is not that it cannot be pressed.
    fn can_be_pressed(e: &IUIAutomationElement) -> windows_core::Result<bool> {
        for way in [
            UIA_IsInvokePatternAvailablePropertyId,
            UIA_IsSelectionItemPatternAvailablePropertyId,
            UIA_IsTogglePatternAvailablePropertyId,
        ] {
            // SAFETY: as above.
            if bool::try_from(&unsafe { e.GetCachedPropertyValue(way) }?)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn to_press(
        all: &[IUIAutomationElement],
        name: &str,
    ) -> windows_core::Result<Option<IUIAutomationElement>> {
        for e in all.iter().rev() {
            let is_text = [UIA_TextControlTypeId, UIA_HeaderControlTypeId];
            let is_it = Self::kind_of(e, name)?.is_some_and(|k| !is_text.contains(&k));
            if is_it && Self::can_be_pressed(e)? {
                return Ok(Some(e.clone()));
            }
        }
        Ok(None)
    }

    fn press(button: &IUIAutomationElement) -> windows_core::Result<()> {
        // SAFETY: as above.
        unsafe {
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

    /// Whether there is something of this very name to press: a text may have the word in it.
    pub fn can_press(&self, word: Word) -> bool {
        self.reads(|all| Self::to_press(all, &word.text()))
            .is_some()
    }

    fn presses_one(&self, name: &str) {
        // The page may have been drawn anew between the two, or the button may wait for something for a moment. Then nobody
        // was told, and it is looked for once more.
        const NOT_ENABLED: HRESULT = HRESULT(0x8004_0200_u32 as i32);
        const GONE: HRESULT = HRESULT(0x8004_0201_u32 as i32);
        until(&format!("“{name}” to press"), LONG, || {
            let button = self.reads(|all| Self::to_press(all, name))?;
            match Self::press(&button) {
                Ok(()) => Some(()),
                Err(e) if [GONE, NOT_ENABLED].contains(&e.code()) => None,
                Err(e) => panic!("{name}: {e}"),
            }
        });
    }

    pub fn post(&self, message: u32, w: usize, l: isize) {
        // SAFETY: a message without pointers.
        unsafe { PostMessageW(Some(self.window), message, WPARAM(w), LPARAM(l)).unwrap() };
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
        runs(self.process)
    }

    pub fn run(&mut self) -> &mut Run {
        self.run.as_mut().unwrap()
    }

    /// Without its window the other process ends as well, where the person has not chosen that it stays.
    fn has_ended(&self) {
        // SAFETY: the handle lives.
        let gone = unsafe { WaitForSingleObject(self.other, 20_000) } == WAIT_OBJECT_0;
        assert!(gone, "the program is there without a window");
    }

    /// Of one whose window is gone already.
    pub fn takes_run(&mut self) -> Run {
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
        if std::thread::panicking() && self.is_there() {
            let things = self.elements().unwrap_or_default();
            let names = things.iter().flat_map(Self::thing).map(|t| t.name);
            let names: Vec<_> = names.filter(|n| !n.is_empty()).collect();
            // Not with `println!`: a second panic here, as nobody reads it any more, would end all the tests.
            let _ = writeln!(std::io::stdout().lock(), "\n{names:?}");
        }
        // SAFETY: closed once.
        unsafe {
            let _ = CloseHandle(self.process);
            let _ = CloseHandle(self.other);
        }
    }
}
