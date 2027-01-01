//! Explorer's own menu, asked for as Explorer asks for it: the DLL is loaded into this test. The extensions are nobody's.
#![cfg(windows)]

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use file_menu::{Group, Item, Menu, Owner, Told};
use windows::core::{s, Interface, GUID, HRESULT, HSTRING, PCSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, LPARAM, WPARAM};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, IClassFactory, IDataObject, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_DataObject, BHID_SFUIObject, IContextMenu, IContextMenu2, IShellExtInit,
    SHCreateShellItemArrayFromIDLists, SHParseDisplayName, CMF_NORMAL, CMINVOKECOMMANDINFO,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, DestroyMenu, GetMenuItemCount, GetMenuItemInfoW, HMENU, MENUITEMINFOW,
    MIIM_ID, MIIM_STRING, MIIM_SUBMENU, WM_INITMENUPOPUP,
};

const CLASS: &str = r"CLSID\{5b1f1c0e-7f0a-4c6e-9a51-3f7e2b8c4d11}";
const CLASS_ID: u128 = 0x5b1f1c0e_7f0a_4c6e_9a51_3f7e2b8c4d11;
const ENTRY: &str = r"*\shellex\ContextMenuHandlers\FinalTools.MenuTest";
const TITLE: &str = "菜单 test";

fn owner(folder: &Path) -> Owner {
    Owner {
        key: "FinalTools.MenuTest",
        class: CLASS_ID,
        dll: ft_plugin_run::build_dll("file-menu-shell"),
        folder: folder.join("dll"),
    }
}

fn told() -> Told {
    let into = vec![
        Item::new("甲", 1).not(&["ftmenua"]),
        Item::new("乙", 2).not(&["ftmenub"]),
        Item::new("合", 3).several(),
    ];
    // More than Explorer shows without a DLL.
    let list = |n: u16| {
        let each = (0..9).map(|m| Item::new(format!("{n}{m}"), 10 * n + m));
        Item::more(format!("第{n}"), each.collect())
    };
    let group = |extensions: &[&str], items| Group {
        extensions: extensions.iter().map(|e| (*e).to_owned()).collect(),
        items,
    };
    Told {
        title: TITLE.into(),
        icon: Some(std::env::current_exe().unwrap().display().to_string()),
        groups: vec![
            group(
                &["ftmenua", "ftmenub"],
                vec![
                    Item::more("转成", into),
                    Item::new("很大", 300).over(1024).line(),
                ],
            ),
            group(&["ftmenuc"], (1..6).map(list).collect()),
        ],
    }
}

/// The labels below the entry, and what comes of choosing `choose`.
fn menu(explorer: bool, files: &[PathBuf], choose: Option<&str>) -> Vec<String> {
    fn walk(menu: HMENU, all: &IContextMenu, above: &str, found: &mut Vec<(String, u32)>) {
        // SAFETY: the menu is the test's own, and no more is written than there is room for.
        unsafe {
            if let Ok(all) = all.cast::<IContextMenu2>() {
                let _ = all.HandleMenuMsg(WM_INITMENUPOPUP, WPARAM(menu.0 as usize), LPARAM(0));
            }
            for n in 0..GetMenuItemCount(Some(menu)) {
                let mut text = [0_u16; 100];
                let mut item = MENUITEMINFOW {
                    cbSize: size_of::<MENUITEMINFOW>() as u32,
                    fMask: MIIM_STRING | MIIM_ID | MIIM_SUBMENU,
                    dwTypeData: PWSTR(text.as_mut_ptr()),
                    cch: text.len() as u32,
                    ..Default::default()
                };
                if GetMenuItemInfoW(menu, n as u32, true, &mut item).is_err() {
                    continue;
                }
                let label = String::from_utf16_lossy(&text[..item.cch as usize]);
                // Of others' entries nothing is asked.
                if above.is_empty() && label != TITLE {
                    continue;
                }
                let label = format!("{above}/{label}");
                if item.hSubMenu.is_invalid() {
                    found.push((label, item.wID));
                } else {
                    walk(item.hSubMenu, all, &label, found);
                }
            }
        }
    }
    // SAFETY: the thread is the test's own, and has an apartment.
    unsafe {
        let ids: Vec<*const ITEMIDLIST> = files
            .iter()
            .map(|f| {
                let mut id = std::ptr::null_mut();
                SHParseDisplayName(&HSTRING::from(f.as_os_str()), None, &mut id, 0, None).unwrap();
                id.cast_const()
            })
            .collect();
        let items = SHCreateShellItemArrayFromIDLists(&ids).unwrap();
        ids.iter().for_each(|id| CoTaskMemFree(Some(id.cast())));
        let all: IContextMenu = if explorer {
            items.BindToHandler(None, &BHID_SFUIObject).unwrap()
        } else {
            let one: IShellExtInit = maker().CreateInstance(None).unwrap();
            let data: IDataObject = items.BindToHandler(None, &BHID_DataObject).unwrap();
            one.Initialize(None, &data, None).unwrap();
            one.cast().unwrap()
        };
        let popup = CreatePopupMenu().unwrap();
        all.QueryContextMenu(popup, 0, 1, 0x7FFF, CMF_NORMAL)
            .ok()
            .unwrap();
        let mut found = Vec::new();
        walk(popup, &all, "", &mut found);
        if let Some(choose) = choose {
            let one = found.iter().find(|f| f.0.ends_with(choose)).unwrap();
            let what = CMINVOKECOMMANDINFO {
                cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
                lpVerb: PCSTR((one.1 - 1) as usize as *const u8),
                nShow: 1,
                ..Default::default()
            };
            all.InvokeCommand(&what).unwrap();
        }
        let _ = DestroyMenu(popup);
        let start = "/菜单 test/";
        let label = |f: (String, u32)| f.0.strip_prefix(start).unwrap_or(&f.0).to_owned();
        found
            .into_iter()
            .map(label)
            .filter(|l| !l.ends_with('/'))
            .collect()
    }
}

fn is_there(key: &str) -> bool {
    let key = format!(r"HKCU\Software\Classes\{key}");
    let asked = Command::new("reg").args(["query", &key]).output().unwrap();
    asked.status.success()
}

fn write(folder: &Path, name: String, bytes: usize) -> PathBuf {
    let path = folder.join(name);
    std::fs::write(&path, vec![0; bytes]).unwrap();
    path
}

/// To be compared: Explorer gives the long names, and the folder may be told of by a short one (RUNNER~1).
fn long(files: &[PathBuf]) -> Vec<PathBuf> {
    files.iter().map(|f| f.canonicalize().unwrap()).collect()
}

/// Whether this process has more rights than Explorer.
fn is_elevated() -> bool {
    let mut is = TOKEN_ELEVATION::default();
    // SAFETY: the token is closed, and no more is written than there is room for.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).unwrap();
        let (to, size) = ((&raw mut is).cast(), size_of_val(&is) as u32);
        let got = GetTokenInformation(token, TokenElevation, Some(to), size, &mut 0);
        CloseHandle(token).unwrap();
        got.unwrap();
    }
    is.TokenIsElevated != 0
}

/// Of the DLL as it was built, without anything that is registered.
fn maker() -> IClassFactory {
    type Get = unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut c_void) -> HRESULT;
    let dll = ft_plugin_run::build_dll("file-menu-shell");
    let mut maker: Option<IClassFactory> = None;
    // SAFETY: the DLL stays, and its function is of the kind that COM says it is.
    unsafe {
        let dll = LoadLibraryW(&HSTRING::from(dll.as_os_str())).unwrap();
        let get = GetProcAddress(dll, s!("DllGetClassObject")).unwrap();
        let get = std::mem::transmute::<unsafe extern "system" fn() -> isize, Get>(get);
        let class = GUID::from_u128(CLASS_ID);
        let to = (&raw mut maker).cast();
        get(&class, &IClassFactory::IID, to).ok().unwrap();
    }
    maker.unwrap()
}

/// Whether Explorer's own menu has the entry. In a process with more rights than Explorer has, as those of GitHub's runners are, it
/// does not even load the DLL. Then the DLL is asked by hand for what Explorer would ask it.
fn is_shown_by_explorer(owner: &Owner, file: &Path) -> bool {
    let all = menu(true, &[file.to_owned()], None);
    if !all.is_empty() {
        return true;
    }
    let mut own = std::fs::read_dir(&owner.folder).unwrap();
    let dll = own.next().unwrap().unwrap().file_name();
    // SAFETY: the name outlives the call.
    let is_loaded = unsafe { GetModuleHandleW(&HSTRING::from(dll)) }.is_ok();
    let by_hand = menu(false, &[file.to_owned()], None);
    println!(
        "Explorer shows nothing: elevated {}, loaded {is_loaded}, by hand {by_hand:?}",
        is_elevated()
    );
    assert!(is_elevated() && !is_loaded);
    false
}

#[test]
fn explorer_shows_it_and_hands_over_what_was_chosen() {
    // SAFETY: the thread is the test's own.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap() };
    let folder = std::env::temp_dir().join(format!("file-menu-{}", std::process::id()));
    std::fs::create_dir(&folder).unwrap();
    let small = write(&folder, "小 一.ftmenua".into(), 10);
    let large = write(&folder, "大.ftmenub".into(), 2000);
    let third = write(&folder, "三.ftmenuc".into(), 10);
    let many: Vec<_> = (0..1000)
        .map(|n| write(&folder, format!("{n}.ftmenub"), 10))
        .collect();
    let own = folder.join("folder.ftmenua");
    std::fs::create_dir(&own).unwrap();

    // What a version that wrote each entry itself left when it was killed, and beside one of them another program's.
    let owner = owner(&folder);
    let former = ["ftmenua", "ftmenub"].map(|e| format!(r"SystemFileAssociations\.{e}"));
    // None of it was there before, so all of it can go again.
    assert!(!former.iter().any(|k| is_there(k)) && !is_there(owner.key));
    let entries = former
        .each_ref()
        .map(|k| format!(r"{k}\shell\{}", owner.key));
    let others = format!(r"{}\shell\Other", former[1]);
    for key in entries.iter().chain([&others, &owner.key.to_owned()]) {
        let key = format!(r"HKCU\Software\Classes\{key}");
        let added = Command::new("reg").args(["add", &key, "/f"]).output();
        assert!(added.unwrap().status.success());
    }

    let (chosen, told_of) = channel();
    let begun = Instant::now();
    let started = Menu::start(owner.clone(), told(), move |files, number| {
        chosen.send((files, number)).unwrap();
    });
    let here = started.unwrap();
    println!("there after {:?}", begun.elapsed());
    assert!(!entries.iter().any(|k| is_there(k)) && !is_there(owner.key));
    assert!(!is_there(&former[0]) && is_there(&others));
    let rest = format!(r"HKCU\Software\Classes\{}", former[1]);
    let removed = Command::new("reg").args(["delete", &rest, "/f"]).output();
    assert!(removed.unwrap().status.success());
    let explorer = is_shown_by_explorer(&owner, &small);
    let menu = |files: &[PathBuf], choose| menu(explorer, files, choose);
    let next = || {
        let wait = Duration::from_secs(20);
        let (files, number): (Vec<_>, _) = told_of.recv_timeout(wait).unwrap();
        (long(&files), number)
    };

    assert_eq!(menu(std::slice::from_ref(&small), Some("乙")), ["转成/乙"]);
    assert_eq!(next(), (long(std::slice::from_ref(&small)), 2));
    let shown = menu(std::slice::from_ref(&large), Some("很大"));
    // With the line above it.
    assert_eq!(shown, ["转成/甲", "", "很大"]);
    assert_eq!(next(), (long(std::slice::from_ref(&large)), 300));
    let begun = Instant::now();
    assert_eq!(menu(&many, Some("合")), ["转成/甲", "转成/合"]);
    let (files, number) = next();
    println!("{} files after {:?}", files.len(), begun.elapsed());
    assert_eq!((files, number), (long(&many), 3));
    let shown = menu(std::slice::from_ref(&third), Some("58"));
    assert_eq!((shown.len(), &*shown[44]), (45, "第5/58"));
    assert_eq!(next(), (long(std::slice::from_ref(&third)), 58));
    // Nothing is the same for these, and this is no file.
    assert!(menu(&[small.clone(), third], None).is_empty());
    assert!(menu(&[own], None).is_empty());

    // Others can still put there what stays, which they could not under a key that is volatile.
    for beside in [CLASS, ENTRY] {
        let key = format!("{beside}-{}", std::process::id());
        assert!(!is_there(&key));
        let key = &*format!(r"HKCU\Software\Classes\{key}");
        let reg = |args: &[&str]| Command::new("reg").args(args).output().unwrap();
        let done = reg(&["add", key, "/f"]);
        assert!(done.status.success(), "{key}: {done:?}");
        assert!(reg(&["delete", key, "/f"]).status.success());
    }

    // Of a program that was killed all of it is still there.
    let class = format!(r"HKCU\Software\Classes\{CLASS}");
    let kept = format!("FinalTools.MenuTest-{}", std::process::id());
    assert!(!is_there(&kept));
    let kept = &*format!(r"HKCU\Software\Classes\{kept}");
    let reg = |args: &[&str]| {
        let done = Command::new("reg").args(args).output().unwrap();
        assert!(done.status.success(), "{args:?}: {done:?}");
    };
    reg(&["copy", &class, kept, "/s", "/f"]);
    let entry = format!(r"HKCU\Software\Classes\{ENTRY}");
    let id = CLASS.split_once('\\').unwrap().1;
    drop(here);
    assert!(!is_there(CLASS) && !is_there(ENTRY));
    assert!(menu(std::slice::from_ref(&small), None).is_empty());
    reg(&["copy", kept, &class, "/s", "/f"]);
    reg(&["delete", kept, "/f"]);
    assert!(is_there(CLASS));
    reg(&["add", &entry, "/ve", "/d", id, "/f"]);
    let left = menu(std::slice::from_ref(&small), None);
    reg(&["delete", &entry, "/f"]);
    reg(&["delete", &class, "/f"]);
    assert!(left.is_empty());
    // The DLL is still in this process, and nothing can delete it.
    let _ = std::fs::remove_dir_all(&folder);
}
