//! What can be told from outside the window, and what Windows' own functions do.
//!
//!   look uia <pid>        the window as a screen reader is told of it, and the dialog by its keys
//!   look modules <pid>    the libraries it holds, by where they are from
//!   look gpu <exe>        whether looking at a sleeping graphics card, or drawing the window, wakes it
//!   look gpuwhy <exe>     when the window wakes it, against as long without the window
//!   look gpurest <exe> <s> <n> [page]...  each page in n windows left alone and minimized for that long, without the moments in
//!                         between: what one does now and then, many do often
//!   look gpusleep <exe> <s>  how soon a card sleeps after a use, without the window and with it, and whether it does for
//!                         that long then
//!   look gpuwatch <exe> <n>  the same in n turns of 30 s each
//!   look disk             the control codes each way of asking about disks sends
//!   look metrics <s>      what the reading of all values asks of devices and of other processes in that long, and the
//!                         libraries it brings in
//!   look agree <s>        those values against Windows' performance monitor, on average over that long
//!   look cost <s>         the processor time all that reading takes, once a second for that long. In a release build
//!   look sequence <n>     the sequence numbers of n processes made one after the other
#![cfg(windows)]

#[path = "look/trace.rs"]
mod trace;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ft_plugin_run::host::Record;
use ft_plugin_run::Run;
use system_monitor::metrics::disks::Disk;
use system_monitor::metrics::hub::Hub;
use system_monitor::metrics::sys::list;
use system_monitor::source::Shown;
use windows::core::{implement, w, Interface, BOOL, BSTR, HSTRING, PCWSTR, PWSTR};
use windows::Wdk::Graphics::Direct3D::*;
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_DeviceDesc, DEVPKEY_Device_PowerData, DEVPROPTYPE,
};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Performance::*;
use windows::Win32::System::Power::GetDevicePowerState;
use windows::Win32::System::ProcessStatus::{K32EnumProcessModules, K32GetModuleFileNameExW};
use windows::Win32::System::Threading::*;
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON};
use windows::Win32::UI::WindowsAndMessaging::*;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args[0].as_str() {
        "uia" => uia(args[1].parse().unwrap()),
        "modules" => modules(args[1].parse().unwrap()),
        "gpu" => gpu(Path::new(&args[1])),
        "gpuwhy" => gpuwhy(Path::new(&args[1])),
        "gpurest" => gpurest(
            Path::new(&args[1]),
            args[2].parse().unwrap(),
            args[3].parse().unwrap(),
            &args[4..],
        ),
        "gpusleep" => gpusleep(Path::new(&args[1]), args[2].parse().unwrap()),
        "gpuwatch" => gpuwatch(Path::new(&args[1]), args[2].parse().unwrap()),
        "disk" => disk(),
        "metrics" => metrics(args[1].parse().unwrap()),
        "cost" => cost(args[1].parse().unwrap()),
        "agree" => agree(args[1].parse().unwrap()),
        "sequence" => sequence(args[1].parse().unwrap()),
        "nothing" => {}
        other => panic!("{other}?"),
    }
}

// --- the screen reader ---

fn window(pid: u32) -> HWND {
    unsafe extern "system" fn each(window: HWND, found: LPARAM) -> BOOL {
        // SAFETY: `found` is the pair below, which outlives `EnumWindows`.
        unsafe {
            let found = &mut *(found.0 as *mut (u32, HWND));
            let mut of = 0;
            GetWindowThreadProcessId(window, Some(&mut of));
            if of == found.0 && IsWindowVisible(window).as_bool() {
                found.1 = window;
            }
        }
        BOOL(1)
    }
    let mut found = (pid, HWND::default());
    // SAFETY: as above.
    unsafe { EnumWindows(Some(each), LPARAM(&raw mut found as isize)).unwrap() };
    found.1
}

#[implement(IUIAutomationEventHandler)]
struct Heard(Arc<Mutex<Vec<String>>>);

impl IUIAutomationEventHandler_Impl for Heard_Impl {
    fn HandleAutomationEvent(
        &self,
        sender: windows_core::Ref<'_, IUIAutomationElement>,
        event: UIA_EVENT_ID,
    ) -> windows_core::Result<()> {
        // SAFETY: a call on an element given to this handler.
        let name = sender
            .as_ref()
            .and_then(|s| unsafe { s.CurrentName().ok() });
        self.0
            .lock()
            .unwrap()
            .push(format!("{} {}", event.0, text(&name.unwrap_or_default())));
        Ok(())
    }
}

/// Every call here is one into COM with arguments that outlive it.
fn uia(pid: u32) {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
        let ui: IUIAutomation =
            CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).unwrap();
        let hwnd = window(pid);
        let root = ui.ElementFromHandle(hwnd).unwrap();
        let _ = ui
            .ElementFromHandle(hwnd)
            .unwrap()
            .FindAll(TreeScope_Subtree, &ui.CreateTrueCondition().unwrap());
        // The tree is made when somebody first asks.
        std::thread::sleep(Duration::from_millis(1500));

        let heard = Arc::new(Mutex::new(Vec::new()));
        let handler: IUIAutomationEventHandler = Heard(heard.clone()).into();
        ui.AddAutomationEventHandler(
            UIA_LiveRegionChangedEventId,
            &root,
            TreeScope_Subtree,
            None,
            &handler,
        )
        .unwrap();

        println!("== tree");
        let began = Instant::now();
        let count = show(&ui, &root, 0, &mut 0);
        println!("{count} elements in {} ms", began.elapsed().as_millis());
        println!("focus: {}", line(&ui.GetFocusedElement().unwrap()));

        println!("== the dialog, by Invoke");
        press(&ui, &root, "结束程序（验证用，不会执行）");
        std::thread::sleep(Duration::from_millis(500));
        let dialog = find(&ui, &root, "结束 1 个程序？").expect("a dialog");
        println!("{}", line(&dialog));
        let modal = dialog.GetCurrentPatternAs::<IUIAutomationWindowPattern>(UIA_WindowPatternId);
        println!("modal: {:?}", modal.and_then(|w| w.CurrentIsModal()));
        println!(
            "IsDialog: {:?}",
            dialog
                .GetCurrentPropertyValue(UIA_IsDialogPropertyId)
                .map(|v| said(&v))
        );
        for name in ["取消", "结束 1 个程序"] {
            let button = find(&ui, &root, name).expect("a button");
            println!(
                "{} focused: {:?}",
                line(&button),
                button.CurrentHasKeyboardFocus()
            );
        }
        press(&ui, &root, "取消");
        std::thread::sleep(Duration::from_millis(1000));
        println!(
            "dialog still there: {}",
            find(&ui, &root, "结束 1 个程序？").is_some()
        );
        let end = find(&ui, &root, "结束程序（验证用，不会执行）").unwrap();
        println!(
            "focus back on the button: {:?}",
            end.CurrentHasKeyboardFocus()
        );
        println!("live region events heard: {:?}", heard.lock().unwrap());
        let _ = ui.RemoveAllEventHandlers();
    }
}

unsafe fn find(
    ui: &IUIAutomation,
    root: &IUIAutomationElement,
    name: &str,
) -> Option<IUIAutomationElement> {
    unsafe {
        let is = ui
            .CreatePropertyCondition(UIA_NamePropertyId, &BSTR::from(name).into())
            .ok()?;
        root.FindFirst(TreeScope_Descendants, &is).ok()
    }
}

unsafe fn press(ui: &IUIAutomation, root: &IUIAutomationElement, name: &str) {
    unsafe {
        let button = find(ui, root, name).unwrap_or_else(|| panic!("no {name}"));
        let invoke: IUIAutomationInvokePattern = button
            .GetCurrentPatternAs(UIA_InvokePatternId)
            .expect("Invoke");
        invoke.Invoke().unwrap();
    }
}

fn text(b: &BSTR) -> String {
    String::from_utf16_lossy(b)
}

/// A number or a yes, as text.
fn said(v: &windows::Win32::System::Variant::VARIANT) -> String {
    match (i32::try_from(v), bool::try_from(v)) {
        (Ok(n), _) => n.to_string(),
        (_, Ok(b)) => b.to_string(),
        _ => String::new(),
    }
}

unsafe fn line(e: &IUIAutomationElement) -> String {
    unsafe {
        let kind = e.CurrentLocalizedControlType().unwrap_or_default();
        let mut out = format!(
            "[{}] \"{}\"",
            text(&kind),
            text(&e.CurrentName().unwrap_or_default())
        );
        let number = |id| {
            e.GetCurrentPropertyValue(id)
                .ok()
                .map(|v| said(&v))
                .filter(|v| v != "0" && !v.is_empty())
        };
        if let (Some(at), Some(of)) = (
            number(UIA_PositionInSetPropertyId),
            number(UIA_SizeOfSetPropertyId),
        ) {
            out += &format!(" {at}/{of}");
        }
        if let Some(level) = number(UIA_LevelPropertyId) {
            out += &format!(" level {level}");
        }
        if let Some(live) = number(UIA_LiveSettingPropertyId) {
            out += &format!(" live {live}");
        }
        if let Ok(item) =
            e.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
        {
            if item.CurrentIsSelected().is_ok_and(|s| s.as_bool()) {
                out += " selected";
            }
        }
        out
    }
}

unsafe fn show(
    ui: &IUIAutomation,
    e: &IUIAutomationElement,
    depth: usize,
    shown: &mut usize,
) -> usize {
    unsafe {
        *shown += 1;
        if *shown < 24 {
            println!("{}{}", "  ".repeat(depth), line(e));
        }
        let walker = ui.ControlViewWalker().unwrap();
        let (mut count, mut child) = (1, walker.GetFirstChildElement(e).ok());
        while let Some(c) = child {
            count += show(ui, &c, depth + 1, shown);
            child = walker.GetNextSiblingElement(&c).ok();
        }
        count
    }
}

// --- the libraries ---

fn modules(pid: u32) {
    let mut by: BTreeMap<String, Vec<String>> = BTreeMap::new();
    // SAFETY: the buffers are as long as said and outlive the calls.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid).unwrap();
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
        for module in &all {
            let mut path = [0; 1024];
            let len = K32GetModuleFileNameExW(Some(process), Some(*module), &mut path);
            let path = String::from_utf16_lossy(&path[..len as usize]);
            let (folder, name) = path.rsplit_once('\\').unwrap_or(("", &path));
            by.entry(folder.to_lowercase())
                .or_default()
                .push(name.to_lowercase());
        }
    }
    for (folder, mut names) in by {
        names.sort();
        println!("{folder} ({})\n    {}", names.len(), names.join(" "));
    }
}

// --- the graphics cards ---

struct Card {
    node: u32,
    name: String,
}

fn cards() -> Vec<Card> {
    let class = w!("{4d36e968-e325-11ce-bfc1-08002be10318}");
    let flags = CM_GETIDLIST_FILTER_CLASS | CM_GETIDLIST_FILTER_PRESENT;
    // SAFETY: the buffers are as long as said and outlive the calls.
    unsafe {
        let mut len = 0;
        assert_eq!(
            CM_Get_Device_ID_List_SizeW(&mut len, class, flags),
            CR_SUCCESS
        );
        let mut ids = vec![0; len as usize];
        assert_eq!(CM_Get_Device_ID_ListW(class, &mut ids, flags), CR_SUCCESS);
        ids.split(|c| *c == 0)
            .filter(|id| !id.is_empty())
            .map(|id| {
                let id = HSTRING::from_wide(id);
                let mut node = 0;
                assert_eq!(
                    CM_Locate_DevNodeW(&mut node, &id, CM_LOCATE_DEVNODE_NORMAL),
                    CR_SUCCESS
                );
                let mut name = [0_u16; 256];
                let mut kind = DEVPROPTYPE::default();
                let mut size = size_of_val(&name) as u32;
                CM_Get_DevNode_PropertyW(
                    node,
                    &DEVPKEY_Device_DeviceDesc,
                    &mut kind,
                    Some(name.as_mut_ptr().cast()),
                    &mut size,
                    0,
                );
                let len = (size as usize / 2).saturating_sub(1);
                Card {
                    node,
                    name: String::from_utf16_lossy(&name[..len]),
                }
            })
            .collect()
    }
}

/// 1 is D0, at work; 4 is D3, asleep. 0: Windows does not say.
fn power(node: u32) -> u32 {
    let mut data = [0_u32; 14];
    let mut kind = DEVPROPTYPE::default();
    let mut size = size_of_val(&data) as u32;
    // SAFETY: the buffer is CM_POWER_DATA's 56 bytes, whose second word is the most recent power state.
    let got = unsafe {
        CM_Get_DevNode_PropertyW(
            node,
            &DEVPKEY_Device_PowerData,
            &mut kind,
            Some(data.as_mut_ptr().cast()),
            &mut size,
            0,
        )
    };
    if got == CR_SUCCESS {
        data[1]
    } else {
        0
    }
}

fn gpu(exe: &Path) {
    let cards = cards();
    for card in &cards {
        println!("{}: D{}", card.name, power(card.node) as i32 - 1);
    }
    let Some(asleep) = cards.iter().find(|c| power(c.node) == 4) else {
        println!("none of them is asleep; nothing to see");
        return;
    };
    // Every 20 ms, whether it was awake.
    let (node, awake, samples, over) = (
        asleep.node,
        Arc::new(AtomicU32::new(0)),
        Arc::new(AtomicU32::new(0)),
        Arc::new(AtomicBool::new(false)),
    );
    let watcher = std::thread::spawn({
        let (awake, samples, over) = (awake.clone(), samples.clone(), over.clone());
        move || {
            while !over.load(Ordering::Relaxed) {
                awake.fetch_add(u32::from(power(node) != 4), Ordering::Relaxed);
                samples.fetch_add(1, Ordering::Relaxed);
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    });
    let step = |what: &str, act: &mut dyn FnMut() -> String| {
        let began = Instant::now();
        while power(node) != 4 && began.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(50));
        }
        if power(node) != 4 {
            println!("{what}: not begun, it did not go back to sleep in 20 s");
            return;
        }
        awake.store(0, Ordering::Relaxed);
        samples.store(0, Ordering::Relaxed);
        let said = act();
        std::thread::sleep(Duration::from_secs(3));
        println!(
            "{what}: awake in {} of {} looks. {said}",
            awake.load(Ordering::Relaxed),
            samples.load(Ordering::Relaxed)
        );
    };
    step("nothing", &mut || {
        std::thread::sleep(Duration::from_secs(5));
        String::new()
    });
    step("DXGI, list and describe", &mut || {
        // SAFETY: calls into COM with arguments that outlive them.
        let names: Vec<String> = unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1().unwrap();
            (0..)
                .map_while(|n| factory.EnumAdapters1(n).ok())
                .map(|a| {
                    a.GetDesc1().map_or(String::new(), |d| {
                        String::from_utf16_lossy(&d.Description)
                            .trim_end_matches('\0')
                            .to_string()
                    })
                })
                .collect()
        };
        format!("order: {names:?}")
    });
    step("D3DKMT, list and open", &mut || {
        format!("{} opened", kmt().len())
    });
    step("D3DKMT, statistics of each", &mut || {
        let all = kmt();
        for _ in 0..3 {
            for a in &all {
                statistics(a.AdapterLuid);
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        format!(
            "{:?}",
            all.iter()
                .map(|a| statistics(a.AdapterLuid))
                .collect::<Vec<_>>()
        )
    });
    step("PDH, GPU Engine and GPU Adapter Memory", &mut || {
        pdh(&[
            w!("\\GPU Engine(*)\\Utilization Percentage"),
            w!("\\GPU Adapter Memory(*)\\Dedicated Usage"),
        ])
    });
    step("the trial window, 8 s", &mut || {
        let drawn = shown(exe, Duration::from_secs(8), None);
        format!("it was drawn: {drawn}")
    });
    // To see that a waking is seen at all.
    step(
        "CONTROL: a Direct3D device on the sleeping card",
        &mut || wakes(&asleep.name),
    );
    over.store(true, Ordering::Relaxed);
    watcher.join().unwrap();
}

/// Uses the card of that name as shortly as can be; what Windows said.
fn wakes(name: &str) -> String {
    // SAFETY: calls into COM with arguments that outlive them.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().unwrap();
        let it = (0..)
            .map_while(|n| factory.EnumAdapters1(n).ok())
            .find(|a| {
                a.GetDesc1().is_ok_and(|d| {
                    String::from_utf16_lossy(&d.Description).trim_end_matches('\0') == name
                })
            });
        let Some(it) = it else {
            return "DXGI does not list it".into();
        };
        let (mut device, mut context) = (None::<ID3D11Device>, None::<ID3D11DeviceContext>);
        let made = D3D11CreateDevice(
            &it.cast::<IDXGIAdapter>().unwrap(),
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_FLAG(0),
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        );
        if let Some(context) = &context {
            context.Flush();
        }
        format!("{made:?}")
    }
}

/// Whether the card sleeps within ten seconds.
fn sleeps(node: u32) -> bool {
    let began = Instant::now();
    while power(node) != 4 {
        if began.elapsed() > Duration::from_secs(10) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

/// When, in ms from the start of `act`, the sleeping card was seen awake: from, to.
fn wakings(node: u32, long: Duration, act: impl FnOnce() + Send) -> Vec<(u128, u128)> {
    sleeps(node);
    watched(node, long, act).0
}

/// The same from now on, and whether it was still awake at the end: then the last time has no end that was seen.
fn watched(node: u32, long: Duration, act: impl FnOnce() + Send) -> (Vec<(u128, u128)>, bool) {
    let mut seen: Vec<(u128, u128)> = Vec::new();
    let mut was = false;
    std::thread::scope(|s| {
        let began = Instant::now();
        s.spawn(act);
        while began.elapsed() < long {
            let at = began.elapsed().as_millis();
            let is = power(node) != 4;
            match seen.last_mut() {
                Some(last) if is && was => last.1 = at,
                _ if is => seen.push((at, at)),
                _ => {}
            }
            was = is;
            std::thread::sleep(Duration::from_millis(5));
        }
    });
    (seen, was)
}

/// A folder that was not there before: what is removed at the end is this program's own.
fn own_folder(name: &str) -> PathBuf {
    static MADE: AtomicU32 = AtomicU32::new(0);
    let (own, n) = (std::process::id(), MADE.fetch_add(1, Ordering::Relaxed));
    let folder = std::env::temp_dir().join(format!("system-monitor-{name}-{own}-{n}"));
    std::fs::create_dir(&folder).unwrap();
    folder
}

fn gpuwhy(exe: &Path) {
    let cards = cards();
    let node = cards
        .iter()
        .find(|c| power(c.node) == 4)
        .expect("one that sleeps")
        .node;
    let long = Duration::from_secs(5);
    let first_card = || {
        // SAFETY: calls into COM with arguments that outlive them.
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1().unwrap();
            let first = factory
                .EnumAdapters1(0)
                .unwrap()
                .cast::<IDXGIAdapter>()
                .unwrap();
            let (mut device, mut context) = (None::<ID3D11Device>, None::<ID3D11DeviceContext>);
            D3D11CreateDevice(
                &first,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .unwrap();
        }
    };
    for n in 0..4 {
        println!("{n} nothing            {:?}", wakings(node, long, || ()));
        println!(
            "{n} device, first card {:?}",
            wakings(node, long, first_card)
        );
        for (name, wish) in [("window", None), ("window, behind", Some("behind"))] {
            let all = wakings(node, long, || {
                shown(exe, Duration::from_millis(3500), wish);
            });
            println!("{n} {name:<18} {all:?}");
        }
        // A window without a graphics device of its own.
        let all = wakings(node, long, || {
            let mut child = Command::new(r"C:\Windows\System32\charmap.exe")
                .spawn()
                .unwrap();
            std::thread::sleep(Duration::from_millis(3500));
            let _ = child.kill();
            let _ = child.wait();
        });
        println!("{n} another's window   {all:?}");
    }
}

/// The program's window for that long, in a folder of its own if it is one for tests; whether there was one.
fn shown(exe: &Path, long: Duration, wish: Option<&str>) -> bool {
    let folder = own_folder("look");
    if let Some(wish) = wish {
        std::fs::write(folder.join(wish), "").unwrap();
    }
    std::env::set_var("SYSTEM_MONITOR_TRIAL", &folder);
    std::env::set_var("SYSTEM_MONITOR_DATA", folder.join("data"));
    let (run, _) = Run::open(exe, Record::Empty);
    std::thread::sleep(long);
    let shown = !window(run.pid()).is_invalid();
    drop(run);
    std::thread::sleep(Duration::from_millis(200));
    let _ = std::fs::remove_dir_all(&folder);
    shown
}

/// SM-SAFE-13: whether what goes on all the time wakes a card, apart from a window's coming and going.
fn gpurest(exe: &Path, seconds: u64, copies: usize, pages: &[String]) {
    let usual = ["settings", "privacy", "about", "trial"].map(str::to_owned);
    let pages = if pages.is_empty() { &usual } else { pages };
    let cards = cards();
    let card = cards.iter().find(|c| power(c.node) == 4);
    let node = card.expect("one that sleeps").node;
    let (long, settled) = (Duration::from_secs(seconds), Duration::from_secs(5));
    // First whether it sleeps for that long at all, without a break: if not, the rest would say nothing.
    let without = wakings(node, 4 * long, || ());
    println!("no window, {} s in a row: {without:?}", 4 * seconds);
    if !without.is_empty() {
        println!("not valid: something else wakes the card. What follows can only be compared");
    }
    let mut sums = [0; 3];
    let mut say = |at: usize, what: &str, page: &str| {
        std::thread::sleep(settled);
        let all = wakings(node, long, || ());
        sums[at] += all.len();
        println!("{page:<9} {what:<10} {all:?}");
    };
    for page in pages {
        say(0, "no window", page);
        let top = own_folder("rest");
        let frame = format!(
            r#"{{"area":{{"x":60,"y":60,"width":1040,"height":720}},"maximized":false,"page":"page-{page}"}}"#
        );
        let mut runs = Vec::new();
        for n in 0..copies {
            let folder = top.join(format!("{page}-{n}"));
            std::fs::create_dir_all(folder.join("data")).unwrap();
            std::fs::write(folder.join("data/window.json"), &frame).unwrap();
            std::fs::write(folder.join("behind"), "").unwrap();
            std::env::set_var("SYSTEM_MONITOR_TRIAL", &folder);
            std::env::set_var("SYSTEM_MONITOR_DATA", folder.join("data"));
            runs.push(Run::open(exe, Record::Empty).0);
        }
        say(1, "open", page);
        for run in &runs {
            let own = window(run.pid());
            assert!(!own.is_invalid(), "no window");
            // SAFETY: a call by value.
            unsafe { ShowWindowAsync(own, SW_SHOWMINNOACTIVE).ok().unwrap() };
        }
        say(2, "minimized", page);
        for run in &runs {
            let own = window(run.pid());
            // SAFETY: a call by value.
            assert!(unsafe { IsIconic(own) }.as_bool(), "not minimized");
        }
        drop(runs);
        std::thread::sleep(Duration::from_secs(1));
        let _ = std::fs::remove_dir_all(&top);
    }
    println!(
        "wakings in {} s each: no window {}, open {}, minimized {}",
        pages.len() as u64 * seconds,
        sums[0],
        sums[1],
        sums[2]
    );
}

/// SM-REQ-331, and 01's proof that a waking is seen: how long after a use the card sleeps again, without the window and with
/// it at the page of performance, and whether it goes on sleeping then.
fn gpusleep(exe: &Path, seconds: u64) {
    let cards = cards();
    let card = cards.iter().find(|c| power(c.node) == 4);
    let card = card.expect("one that sleeps");
    let asleep_again = || {
        if !sleeps(card.node) {
            println!("  not valid: it was awake before the use");
            return None;
        }
        let (seen, is_awake) = watched(card.node, Duration::from_secs(90), || {
            wakes(&card.name);
        });
        println!("  a use, awake at {seen:?}");
        if is_awake && seen.last().is_some_and(|(from, _)| *from < 5000) {
            println!("  it did not sleep again in 90 s");
            return None;
        }
        // One use may be seen as two times awake. What comes much later is somebody else's.
        let own = seen.iter().take_while(|(from, _)| *from < 5000);
        own.last().map(|(_, to)| *to)
    };
    println!("without the window:");
    let without: Vec<_> = (0..5).map(|_| asleep_again()).collect();
    let folder = own_folder("sleep");
    std::fs::create_dir(folder.join("data")).unwrap();
    let frame = r#"{"area":{"x":60,"y":60,"width":1040,"height":720},"maximized":false,"page":"page-performance"}"#;
    std::fs::write(folder.join("data/window.json"), frame).unwrap();
    std::fs::write(folder.join("behind"), "").unwrap();
    std::env::set_var("SYSTEM_MONITOR_TRIAL", &folder);
    std::env::set_var("SYSTEM_MONITOR_DATA", folder.join("data"));
    let (run, _) = Run::open(exe, Record::Empty);
    // Without a window all that follows would say nothing.
    let is_there = || assert!(!window(run.pid()).is_invalid(), "not valid: no window");
    std::thread::sleep(Duration::from_secs(20));
    is_there();
    println!("with it:");
    let with: Vec<_> = (0..5).map(|_| asleep_again()).collect();
    is_there();
    let after = wakings(card.node, Duration::from_secs(seconds), || ());
    is_there();
    println!("asleep after (ms): without {without:?}, with {with:?}");
    println!("then in {seconds} s awake at {after:?}");
    drop(run);
    std::thread::sleep(Duration::from_secs(1));
    let _ = std::fs::remove_dir_all(&folder);
}

fn gpuwatch(exe: &Path, turns: usize) {
    let cards = cards();
    let node = cards
        .iter()
        .find(|c| power(c.node) == 4)
        .expect("one that sleeps")
        .node;
    let (mut without, mut with) = (0, 0);
    for n in 0..turns {
        let long = Duration::from_secs(30);
        let a = wakings(node, long, || ());
        let b = wakings(node, long, || {
            shown(exe, Duration::from_millis(29_500), None);
        });
        (without, with) = (without + a.len(), with + b.len());
        println!("{n} without {a:?}\n{n} with    {b:?}");
    }
    println!(
        "wakings without the window {without}, with it {with}, in {} s each",
        turns * 30
    );
}

fn kmt() -> Vec<D3DKMT_ADAPTERINFO> {
    // SAFETY: first the number, then a list of that many.
    unsafe {
        let mut ask = D3DKMT_ENUMADAPTERS2::default();
        assert_eq!(D3DKMTEnumAdapters2(&mut ask), STATUS_SUCCESS);
        let mut all = vec![D3DKMT_ADAPTERINFO::default(); ask.NumAdapters as usize];
        ask.pAdapters = all.as_mut_ptr();
        assert_eq!(D3DKMTEnumAdapters2(&mut ask), STATUS_SUCCESS);
        all.truncate(ask.NumAdapters as usize);
        for a in &all {
            let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER {
                hAdapter: a.hAdapter,
            });
        }
        all
    }
}

fn statistics(of: LUID) -> String {
    let mut ask = D3DKMT_QUERYSTATISTICS {
        Type: D3DKMT_QUERYSTATISTICS_ADAPTER,
        AdapterLuid: of,
        ..Default::default()
    };
    // SAFETY: the structure is whole and outlives the call; the answer is the kind asked for.
    unsafe {
        // It writes the answer where the question was.
        let status = D3DKMTQueryStatistics(&raw mut ask);
        if status != STATUS_SUCCESS {
            return format!("{:#x}", status.0);
        }
        let nodes = ask.QueryResult.AdapterInformation.NodeCount;
        format!("{nodes} nodes")
    }
}

fn pdh(paths: &[PCWSTR]) -> String {
    // SAFETY: the handles are used while the query is open.
    unsafe {
        let mut query = PDH_HQUERY::default();
        assert_eq!(PdhOpenQueryW(None, 0, &mut query), 0);
        let mut added = Vec::new();
        for path in paths {
            let mut counter = PDH_HCOUNTER::default();
            added.push(PdhAddEnglishCounterW(query, *path, 0, &mut counter));
        }
        let mut last = 0;
        for _ in 0..3 {
            last = PdhCollectQueryData(query);
            std::thread::sleep(Duration::from_millis(500));
        }
        PdhCloseQuery(query);
        format!("added {added:x?}, collected {last:#x}")
    }
}

// --- the disks ---

fn disk() {
    trace::start();
    let tell = |what: &str, said: String| {
        std::thread::sleep(Duration::from_millis(150));
        println!("== {what}: {said}\n{}", trace::told(&trace::take()));
    };
    tell("nothing", String::new());
    // SAFETY: the buffers are as long as said and outlive the calls.
    unsafe {
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        // Without any right to it, as an ordinary person has none.
        let disk = CreateFileW(
            w!("\\\\.\\PhysicalDrive0"),
            0,
            share,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        );
        tell(
            "open PhysicalDrive0 with no rights",
            format!("{:?}", disk.as_ref().map(|_| "ok")),
        );
        let volume = CreateFileW(
            w!("\\\\.\\C:"),
            0,
            share,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
        .unwrap();
        if let Ok(disk) = disk {
            let mut on = BOOL(0);
            let asked = GetDevicePowerState(disk, &mut on);
            tell(
                "GetDevicePowerState",
                format!("{asked:?} on {}", on.as_bool()),
            );
            for (name, handle, code, input) in [
                ("device number", disk, 0x002D_1080, None),
                ("property 0", disk, 0x002D_1400, Some([0_u32, 0, 0])),
                ("property 7", disk, 0x002D_1400, Some([7, 0, 0])),
                ("geometry ex", disk, 0x0007_00A0, None),
                ("performance", disk, 0x0007_0020, None),
                ("volume extents", volume, 0x0056_0000, None),
            ] {
                let (mut out, mut got) = ([0_u8; 4096], 0);
                let input = input
                    .as_ref()
                    .map(|i| (i.as_ptr().cast(), 12))
                    .unwrap_or((std::ptr::null(), 0));
                let done = DeviceIoControl(
                    handle,
                    code,
                    Some(input.0),
                    input.1,
                    Some(out.as_mut_ptr().cast()),
                    4096,
                    Some(&mut got),
                    None,
                );
                tell(name, format!("{done:?}, {got} bytes"));
            }
        }
        tell("GetLogicalDrives", format!("{:b}", GetLogicalDrives()));
        tell("GetDriveTypeW", GetDriveTypeW(w!("C:\\")).to_string());
        let mut name = [0; 260];
        tell(
            "GetVolumeNameForVolumeMountPointW",
            format!(
                "{:?}",
                GetVolumeNameForVolumeMountPointW(w!("C:\\"), &mut name)
            ),
        );
        let mut need = 0;
        let volume_name = PCWSTR(name.as_ptr());
        tell(
            "GetVolumePathNamesForVolumeNameW",
            format!(
                "{:?}",
                GetVolumePathNamesForVolumeNameW(volume_name, Some(&mut [0; 260]), &mut need)
            ),
        );
        tell(
            "QueryDosDeviceW",
            QueryDosDeviceW(w!("C:"), Some(&mut [0; 1024])).to_string(),
        );
        let (mut free, mut total) = (0, 0);
        tell(
            "GetDiskFreeSpaceExW",
            format!(
                "{:?}",
                GetDiskFreeSpaceExW(w!("C:\\"), Some(&mut free), Some(&mut total), None)
            ),
        );
        let version = GetFileVersionInfoSizeW(w!("C:\\Windows\\explorer.exe"), None);
        tell("GetFileVersionInfoSizeW", version.to_string());
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        let mut icon = SHFILEINFOW::default();
        let size = size_of_val(&icon) as u32;
        let got = SHGetFileInfoW(
            w!("C:\\Windows\\explorer.exe"),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut icon),
            size,
            SHGFI_ICON,
        );
        tell("SHGetFileInfoW, icon", got.to_string());
        let mut process = [0; 1024];
        let mut len = 1024;
        let path = QueryFullProcessImageNameW(
            GetCurrentProcess(),
            PROCESS_NAME_WIN32,
            PWSTR(process.as_mut_ptr()),
            &mut len,
        );
        tell("QueryFullProcessImageNameW", format!("{path:?}"));
    }
    tell(
        "PDH, PhysicalDisk",
        pdh(&[w!("\\PhysicalDisk(*)\\Disk Read Bytes/sec")]),
    );
    tell(
        "PDH, LogicalDisk",
        pdh(&[w!("\\LogicalDisk(*)\\% Free Space")]),
    );
}

// --- the values ---

/// Has all values read for so long, and gives each new state to `each`.
fn read(seconds: u64, each: impl FnMut(&Hub, Instant)) {
    read_until(Instant::now() + Duration::from_secs(seconds), each);
}

fn read_until(end: Instant, mut each: impl FnMut(&Hub, Instant)) {
    let mut hub = Hub::new(Duration::from_secs(1), || {});
    while Instant::now() < end {
        let now = Instant::now();
        if hub.tick(now) {
            each(&hub, now);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Looked at only when there is something to do, as the window does it.
fn cost(seconds: u64) {
    let time = || {
        let mut times = [FILETIME::default(); 4];
        let [made, ended, kernel, user] = &mut times;
        // SAFETY: places that outlive the call; the handle is a constant.
        unsafe { GetProcessTimes(GetCurrentProcess(), made, ended, kernel, user).unwrap() };
        let ticks = |t: &FILETIME| {
            f64::from(t.dwHighDateTime) * 429.4967296 + f64::from(t.dwLowDateTime) / 1e7
        };
        ticks(&times[2]) + ticks(&times[3])
    };
    let (wake, woken) = std::sync::mpsc::channel();
    let mut hub = Hub::new(Duration::from_secs(1), move || {
        let _ = wake.send(());
    });
    // The first readings are more than the later ones.
    let mut before = None;
    let began = Instant::now();
    let (mut looks, mut changes) = (0, 0);
    while began.elapsed() < Duration::from_secs(seconds + 5) {
        let now = Instant::now();
        changes += u32::from(hub.tick(now));
        looks += 1;
        if before.is_none() && began.elapsed() > Duration::from_secs(5) {
            before = Some(time());
            (looks, changes) = (0, 0);
        }
        let _ = woken.recv_timeout(hub.due(now).saturating_duration_since(now));
    }
    let used = (time() - before.unwrap()) / seconds as f64;
    let processors = std::thread::available_parallelism().unwrap().get() as f64;
    println!(
        "{:.1} ms a second, {:.3}% of {processors} processors; looked {looks} times, {changes} with something new",
        used * 1e3,
        used / processors * 100.
    );
}

fn metrics(seconds: u64) {
    trace::start();
    let before = libraries();
    let mut updates = 0;
    read(seconds, |hub, _| updates = hub.updates());
    println!("{updates} updates\n{}", trace::told(&trace::take()));
    for (rights, (times, refused)) in trace::rights() {
        // The four of SM-REQ-333.
        let more = rights & !(0x1000 | 0x0400 | 0x0010 | 0x0010_0000);
        let word = if more == 0 { "允许" } else { "不允许 !!" };
        println!("OpenProcess {rights:#x} ×{times}，被拒绝 {refused}，{word}");
    }
    for library in libraries().difference(&before) {
        println!("{library}");
    }
}

fn libraries() -> std::collections::BTreeSet<String> {
    let mut all = vec![HMODULE::default(); 1024];
    let mut need = 0;
    // SAFETY: the buffers are as long as said and outlive the calls.
    unsafe {
        let own = GetCurrentProcess();
        let long = size_of_val(&all[..]) as u32;
        K32EnumProcessModules(own, all.as_mut_ptr(), long, &mut need).unwrap();
        all.truncate(need as usize / size_of::<HMODULE>());
        let name = |module: &HMODULE| {
            let mut name = [0; 512];
            let long = K32GetModuleFileNameExW(Some(own), Some(*module), &mut name);
            String::from_utf16_lossy(&name[..long as usize])
        };
        all.iter().map(name).collect()
    }
}

/// What was read of something, and when.
type Samples = Vec<(Instant, f64)>;

/// Each of ours with the one of theirs that was taken at the same time. Both are of the second before, so what only one
/// of them has seen is left out.
fn pairs(ours: &Samples, theirs: &Samples) -> Vec<(f64, f64)> {
    let mut theirs = theirs.iter().peekable();
    let near = Duration::from_millis(500);
    let of = |(at, own): &(Instant, f64)| {
        while theirs.next_if(|(then, _)| *then + near <= *at).is_some() {}
        let (_, other) = theirs.next_if(|(then, _)| *then < *at + near)?;
        Some((*own, *other))
    };
    ours.iter().filter_map(of).collect()
}

/// SM-REQ-321: the means over the same time.
fn agree(seconds: u64) {
    // Both begin and end at the same moment, and are read at the same moments: a second after the first, and so on.
    let began = Instant::now() + Duration::from_millis(500);
    let end = began + Duration::from_secs(seconds);
    let wait_for = |at: Instant| std::thread::sleep(at.saturating_duration_since(Instant::now()));
    let theirs = std::thread::spawn({
        // SAFETY: the handles are used while the query is open, and the buffers are as long as said.
        move || unsafe {
            let paths = [
                w!("\\Processor Information(_Total)\\% Processor Time"),
                w!("\\Memory\\Available Bytes"),
                w!("\\PhysicalDisk(_Total)\\Disk Read Bytes/sec"),
                w!("\\PhysicalDisk(_Total)\\Disk Write Bytes/sec"),
            ];
            let network = [
                w!("\\Network Interface(*)\\Bytes Received/sec"),
                w!("\\Network Interface(*)\\Bytes Sent/sec"),
            ];
            let mut query = PDH_HQUERY::default();
            assert_eq!(PdhOpenQueryW(None, 0, &mut query), 0);
            let add = |path| {
                let mut counter = PDH_HCOUNTER::default();
                assert_eq!(PdhAddEnglishCounterW(query, path, 0, &mut counter), 0);
                counter
            };
            let (one, many) = (paths.map(add), network.map(add));
            // The first is only what the next is compared with.
            let is_there = |of: &PDH_FMT_COUNTERVALUE| of.CStatus <= PDH_CSTATUS_NEW_DATA;
            wait_for(began);
            let mut had = PdhCollectQueryData(query);
            let mut one_by_one = [(); 4].map(|()| Samples::new());
            let mut each: BTreeMap<String, [Samples; 2]> = BTreeMap::new();
            for second in 1..seconds {
                wait_for(began + Duration::from_secs(second));
                let at = Instant::now();
                let has = PdhCollectQueryData(query);
                if std::mem::replace(&mut had, has) != 0 || has != 0 {
                    continue;
                }
                for (all, counter) in one_by_one.iter_mut().zip(one) {
                    let mut value = PDH_FMT_COUNTERVALUE::default();
                    let said =
                        PdhGetFormattedCounterValue(counter, PDH_FMT_DOUBLE, None, &mut value);
                    if said == 0 && is_there(&value) {
                        all.push((at, value.Anonymous.doubleValue));
                    }
                }
                for (n, counter) in many.iter().enumerate() {
                    let (mut size, mut items) = (0, 0);
                    let format = PDH_FMT_DOUBLE;
                    PdhGetFormattedCounterArrayW(*counter, format, &mut size, &mut items, None);
                    let mut all = vec![0_u64; size as usize / 8 + 1];
                    let to: *mut PDH_FMT_COUNTERVALUE_ITEM_W = all.as_mut_ptr().cast();
                    let to = Some(to);
                    if PdhGetFormattedCounterArrayW(*counter, format, &mut size, &mut items, to)
                        != 0
                    {
                        continue;
                    }
                    let items = std::slice::from_raw_parts(all.as_ptr().cast(), items as usize);
                    for item in items {
                        let item: &PDH_FMT_COUNTERVALUE_ITEM_W = item;
                        if is_there(&item.FmtValue) {
                            let name = item.szName.to_string().unwrap();
                            let value = item.FmtValue.Anonymous.doubleValue;
                            each.entry(name).or_default()[n].push((at, value));
                        }
                    }
                }
            }
            PdhCloseQuery(query);
            (one_by_one, each)
        }
    });
    let (mut processors, mut memory) = (Samples::new(), Samples::new());
    let mut disks_moved: [Samples; 2] = Default::default();
    // By its own key: two of one kind have one name.
    let mut moved: BTreeMap<(u64, u128), (String, [Samples; 2])> = BTreeMap::new();
    let mut last = (None, None, None);
    // Of each disk, when what was counted of it last was read.
    let mut counted: BTreeMap<String, Instant> = BTreeMap::new();
    let mut total = 0.;
    wait_for(began);
    read_until(end, |hub, now| {
        if last.0.replace(hub.processors.read_at()) != Some(hub.processors.read_at()) {
            let all = hub.processors.shown(now).and_then(|p| p.all).value();
            processors.extend(all.map(|all| (hub.processors.read_at(), all)));
        }
        if last.1.replace(hub.memory.read_at()) != Some(hub.memory.read_at()) {
            if let Some(m) = hub.memory.shown(now).value() {
                total = m.total as f64;
                memory.push((hub.memory.read_at(), m.used() as f64));
            }
        }
        if last.2.replace(hub.network.read_at()) != Some(hub.network.read_at()) {
            let network = hub.network.shown(now).value();
            for each in network
                .iter()
                .flat_map(|n| &n.each)
                .filter(|n| n.is_hardware)
            {
                let at = hub.network.read_at();
                let new = || (each.kind.shown(), Default::default());
                let (_, of) = moved.entry(each.key).or_insert_with(new);
                of[0].extend(each.received.value().map(|v| (at, v)));
                of[1].extend(each.sent.value().map(|v| (at, v)));
            }
        }
        let disks = hub.disks(now).value().unwrap_or_default();
        let at: BTreeMap<_, _> = disks
            .iter()
            .map(|d| (d.of.path.clone(), d.read_at))
            .collect();
        if !at.keys().eq(counted.keys()) {
            // Other disks: what comes next of each is the first of a new sum.
            counted = at;
        } else if !at.is_empty() && at.iter().all(|(of, at)| counted[of] != *at) {
            counted = at;
            let at = disks.iter().map(|d| d.read_at).max().unwrap();
            let sum = |part: fn(&Disk) -> Shown<f64>| {
                let each = disks.iter().map(|d| d.shown.and_then(part).value());
                each.sum::<Option<f64>>()
            };
            disks_moved[0].extend(sum(|d| d.read).map(|v| (at, v)));
            disks_moved[1].extend(sum(|d| d.written).map(|v| (at, v)));
        }
    });
    let (one, each) = theirs.join().unwrap();
    // The mean of each, and of how many pairs. None if there are none.
    let means = |ours: &Samples, theirs: &Samples| {
        let all = pairs(ours, theirs);
        let count = all.len() as f64;
        let mean = |of: fn(&(f64, f64)) -> f64| all.iter().map(of).sum::<f64>() / count;
        (!all.is_empty()).then(|| (mean(|p| p.0), mean(|p| p.1), all.len()))
    };
    match means(&processors, &one[0]) {
        Some((ours, theirs, count)) => {
            let (ours, apart) = (ours * 100., ours * 100. - theirs);
            println!(
                "processors: {ours:.2}% against {theirs:.2}%: {apart:+.2} points, {count} pairs"
            );
        }
        None => println!("processors: cannot be compared"),
    }
    match means(&memory, &one[1]) {
        Some((ours, free, count)) => {
            let theirs = total - free;
            let apart = (ours - theirs) / total * 100.;
            println!(
                "memory in use: {ours:.0} against {theirs:.0}: {apart:+.2}% of all, {count} pairs"
            );
        }
        None => println!("memory in use: cannot be compared"),
    }
    let tell = |name: &str, ours: &[Samples; 2], theirs: [&Samples; 2]| {
        for (way, (ours, theirs)) in ["in", "out"].iter().zip(ours.iter().zip(theirs)) {
            let Some((ours, theirs, count)) = means(ours, theirs) else {
                println!("{name}, {way}: cannot be compared");
                continue;
            };
            let apart = (ours - theirs) / theirs * 100.;
            // Below 100 KB/s it does not count.
            let apart = match theirs < 1e5 {
                true => "too little to compare".to_owned(),
                false => format!("{apart:+.2}%"),
            };
            println!("{name}, {way}: {ours:.0} B/s against {theirs:.0}: {apart}, {count} pairs");
        }
    };
    tell("all disks", &disks_moved, [&one[2], &one[3]]);
    // The performance monitor writes some signs of the names otherwise.
    let plain = |name: &str| name.replace(|c: char| !c.is_alphanumeric(), "");
    for (name, ours) in moved.values() {
        let is_it = |of: &str| plain(of) == plain(name);
        let theirs: Vec<_> = each.iter().filter(|(of, _)| is_it(of)).collect();
        let own = moved.values().filter(|(of, _)| is_it(of)).count();
        match (own, &theirs[..]) {
            (1, [(_, [received, sent])]) => tell(name, ours, [received, sent]),
            (1, []) => println!("{name}: not in the performance monitor"),
            _ => println!("{name}: there are several of that name, which cannot be told apart"),
        }
    }
}

// --- the sequence numbers ---

fn sequence(times: usize) {
    let numbers = || match list::sequences().unwrap() {
        list::Sequences::Of(all) => all,
        other => panic!("{other:?}"),
    };
    let all = numbers();
    let list = list::processes().unwrap().0;
    let without: Vec<_> = list
        .iter()
        .filter(|p| !all.contains_key(&p.pid))
        .map(|p| p.pid)
        .collect();
    println!(
        "{} processes, {} have a sequence number; in between came or went {without:?}",
        list.len(),
        all.len()
    );
    let of: HashMap<u32, &list::Raw> = list.iter().map(|p| (p.pid, p)).collect();
    let (mut pairs, mut older) = (0, 0);
    for p in &list {
        // A parent that Windows' own times say was there first.
        if let Some(q) = of
            .get(&p.parent)
            .filter(|q| q.pid != p.pid && q.pid != 0 && q.created <= p.created)
        {
            // One that began between the two looks has no number in the first.
            if let (Some(q), Some(p)) = (all.get(&q.pid), all.get(&p.pid)) {
                pairs += 1;
                older += usize::from(q < p);
            }
        }
    }
    println!("parents that are older by the clock: {pairs}, of them older by number: {older}");

    // Made and gone, one after the other.
    let me = std::env::current_exe().unwrap();
    let (mut last, mut falls, mut missing) = (0, 0, 0);
    let mut before: HashMap<u32, u64> = HashMap::new();
    let mut reused = 0;
    let began = Instant::now();
    let mut made = 0;
    while made < times && began.elapsed() < Duration::from_secs(100) {
        let mut child = Command::new(&me).arg("nothing").spawn().unwrap();
        // The handle in `child` keeps the number from being given again until it is dropped.
        match numbers().get(&child.id()) {
            Some(&number) => {
                falls += usize::from(number <= last);
                last = number;
                if let Some(old) = before.insert(child.id(), number) {
                    reused += 1;
                    assert_ne!(old, number);
                }
            }
            None => missing += 1,
        }
        child.wait().unwrap();
        made += 1;
    }
    println!("made {made}: not growing {falls}, gone before the look {missing}, numbers used again {reused}, each with another sequence number");

    // One that is held is not given again.
    let mut held = Command::new(&me).arg("nothing").spawn().unwrap();
    held.wait().unwrap();
    let mut again = 0;
    for _ in 0..200 {
        let mut child = Command::new(&me).arg("nothing").spawn().unwrap();
        again += usize::from(child.id() == held.id());
        child.wait().unwrap();
    }
    println!("held after its end: its number was given to {again} of 200 others");
}
