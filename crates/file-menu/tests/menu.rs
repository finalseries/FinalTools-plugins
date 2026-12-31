//! Explorer's own menu, asked for as Explorer asks for it: the DLL is loaded into this test. The extensions are nobody's.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use file_menu::{Group, Item, Menu, Owner, Told};
use windows::core::{w, Interface, HSTRING, PCSTR, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, LocalFree, HANDLE, HLOCAL, LPARAM, WPARAM};
use windows::Win32::Security::Authorization::ConvertStringSidToSidW;
use windows::Win32::Security::{
    SetTokenInformation, TokenIntegrityLevel, PSID, SID_AND_ATTRIBUTES, TOKEN_ADJUST_DEFAULT,
    TOKEN_MANDATORY_LABEL, TOKEN_QUERY,
};
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_SFUIObject, IContextMenu, IContextMenu2, SHCreateShellItemArrayFromIDLists,
    SHParseDisplayName, CMF_NORMAL, CMINVOKECOMMANDINFO,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, DestroyMenu, GetMenuItemCount, GetMenuItemInfoW, HMENU, MENUITEMINFOW,
    MIIM_ID, MIIM_STRING, MIIM_SUBMENU, WM_INITMENUPOPUP,
};

const CLASS: &str = r"CLSID\{5b1f1c0e-7f0a-4c6e-9a51-3f7e2b8c4d11}";
const ENTRY: &str = r"*\shellex\ContextMenuHandlers\FinalTools.MenuTest";
const TITLE: &str = "菜单 test";

fn owner(folder: &Path) -> Owner {
    Owner {
        key: "FinalTools.MenuTest",
        class: 0x5b1f1c0e_7f0a_4c6e_9a51_3f7e2b8c4d11,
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
fn menu(files: &[PathBuf], choose: Option<&str>) -> Vec<String> {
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
        let all: IContextMenu = items.BindToHandler(None, &BHID_SFUIObject).unwrap();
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

/// As Explorer is run. In a process with more rights, as those of GitHub's runners are, COM loads no DLL that is registered for
/// one person: <https://learn.microsoft.com/en-us/windows/win32/com/com-registry-keys>.
fn with_no_more_rights_than_explorer() {
    const MEDIUM: PCWSTR = w!("S-1-16-8192");
    // SAFETY: the token is this process's own, which may always be given less, and all that is made is freed.
    unsafe {
        let mut token = HANDLE::default();
        let how = TOKEN_ADJUST_DEFAULT | TOKEN_QUERY;
        OpenProcessToken(GetCurrentProcess(), how, &mut token).unwrap();
        let mut medium = PSID::default();
        ConvertStringSidToSidW(MEDIUM, &mut medium).unwrap();
        let level = TOKEN_MANDATORY_LABEL {
            Label: SID_AND_ATTRIBUTES {
                Sid: medium,
                // SE_GROUP_INTEGRITY
                Attributes: 0x20,
            },
        };
        let size = size_of_val(&level) as u32;
        let level = (&raw const level).cast();
        let set = SetTokenInformation(token, TokenIntegrityLevel, level, size);
        LocalFree(Some(HLOCAL(medium.0)));
        CloseHandle(token).unwrap();
        set.unwrap();
    }
}

#[test]
fn explorer_shows_it_and_hands_over_what_was_chosen() {
    with_no_more_rights_than_explorer();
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

    let (chosen, told_of) = channel();
    let begun = Instant::now();
    let started = Menu::start(owner(&folder), told(), move |files, number| {
        chosen.send((files, number)).unwrap();
    });
    let here = started.unwrap();
    println!("there after {:?}", begun.elapsed());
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

    // Of a program that was killed all of it is still there.
    let class = format!(r"HKCU\Software\Classes\{CLASS}");
    let kept = folder.join("kept.reg");
    let reg = |args: &[&str]| {
        let done = Command::new("reg").args(args).output().unwrap();
        assert!(done.status.success(), "{done:?}");
    };
    reg(&["export", &class, kept.to_str().unwrap()]);
    let entry = format!(r"HKCU\Software\Classes\{ENTRY}");
    let id = CLASS.split_once('\\').unwrap().1;
    drop(here);
    assert!(!is_there(CLASS) && !is_there(ENTRY));
    assert!(menu(std::slice::from_ref(&small), None).is_empty());
    reg(&["import", kept.to_str().unwrap()]);
    reg(&["add", &entry, "/ve", "/d", id, "/f"]);
    let left = menu(std::slice::from_ref(&small), None);
    reg(&["delete", &entry, "/f"]);
    reg(&["delete", &class, "/f"]);
    assert!(left.is_empty());
    // The DLL is still in this process, and nothing can delete it.
    let _ = std::fs::remove_dir_all(&folder);
}
