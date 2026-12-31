//! Explorer's own menu, asked for as Explorer asks for it. The extensions are nobody's.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use file_menu::{Group, Item, Menu, Owner, MOST, MOST_FILES};
use windows::core::{Interface, HSTRING, PCSTR, PWSTR};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_SFUIObject, IContextMenu, IContextMenu2, SHCreateShellItemArrayFromIDLists,
    SHParseDisplayName, CMF_NORMAL, CMINVOKECOMMANDINFO,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, DestroyMenu, GetMenuItemCount, GetMenuItemInfoW, HMENU, MENUITEMINFOW,
    MIIM_ID, MIIM_STRING, MIIM_SUBMENU, WM_INITMENUPOPUP,
};

fn owner() -> Owner {
    Owner {
        key: "FinalTools.MenuTest",
        class: 0x5b1f1c0e_7f0a_4c6e_9a51_3f7e2b8c4d11,
        title: "菜单 test".into(),
        icon: None,
    }
}

fn groups() -> Vec<Group> {
    let into = vec![
        Item::new("甲", 1).not(&["ftmenua"]),
        Item::new("乙", 2).not(&["ftmenub"]),
    ];
    vec![
        Group {
            name: "Test",
            title: None,
            extensions: vec!["ftmenua", "ftmenub"],
            items: vec![
                Item::more("转成", into),
                Item::new("很大", 300).over(1024).line(),
            ],
        },
        full(0),
    ]
}

/// As many as there may be, and so many more. One is not for these files.
fn full(more: u16) -> Group {
    let list = |n: u16| {
        let each = (0..3 + more).map(|m| Item::new(format!("{n}{m}"), 10 * n + m));
        Item::more(format!("第{n}"), each.collect())
    };
    let mut items: Vec<_> = (1..5).map(list).collect();
    items.insert(0, Item::new("没有", 9).not(&["ftmenuc"]));
    Group {
        name: "Full",
        title: Some("菜单 test 二".into()),
        extensions: vec!["ftmenuc"],
        items,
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
                if above.is_empty() && !label.starts_with(&owner().title) {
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

#[test]
fn explorer_shows_it_and_hands_over_what_was_chosen() {
    // SAFETY: the thread is the test's own.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap() };
    let folder = std::env::temp_dir().join(format!("file-menu-{}", std::process::id()));
    std::fs::create_dir(&folder).unwrap();
    let small = write(&folder, "小 一.ftmenua".into(), 10);
    let large = write(&folder, "大.ftmenub".into(), 2000);
    let many: Vec<_> = (0..=MOST_FILES)
        .map(|n| write(&folder, format!("{n}.ftmenub"), 10))
        .collect();

    // Somebody else has something there, which stays, and could write more.
    let others = r"HKCU\Software\Classes\SystemFileAssociations\.ftmenub\shell\Other";
    let reg = |args: &[&str]| {
        Command::new("reg")
            .args(args)
            .output()
            .unwrap()
            .status
            .success()
    };
    assert!(reg(&["add", others, "/f"]));

    let none = Menu::start(owner(), vec![full(1)], |_, _| {});
    assert!(none.is_err_and(|e| e.kind() == std::io::ErrorKind::InvalidInput));

    let (chosen, told) = channel();
    let begun = Instant::now();
    let started = Menu::start(owner(), groups(), move |files, number| {
        chosen.send((files, number)).unwrap();
    });
    let here = started.unwrap();
    println!("there after {:?}", begun.elapsed());
    let next = || {
        let (files, number): (Vec<_>, _) = told.recv_timeout(Duration::from_secs(20)).unwrap();
        (long(&files), number)
    };

    assert_eq!(menu(std::slice::from_ref(&small), Some("乙")), ["转成/乙"]);
    assert_eq!(next(), (long(std::slice::from_ref(&small)), 2));
    let shown = menu(std::slice::from_ref(&large), Some("很大"));
    // With the line above it.
    assert_eq!(shown, ["转成/甲", "", "很大"]);
    assert_eq!(next(), (long(std::slice::from_ref(&large)), 300));
    let begun = Instant::now();
    assert_eq!(menu(&many[1..], Some("甲")), ["转成/甲"]);
    let (files, number) = next();
    println!("{} files after {:?}", files.len(), begun.elapsed());
    assert_eq!((files, number), (long(&many[1..]), 1));
    // Explorer says nothing of those there is no room for.
    let third = write(&folder, "三.ftmenuc".into(), 10);
    assert_eq!(full(0).count("ftmenuc"), MOST);
    let shown = menu(std::slice::from_ref(&third), Some("42"));
    assert_eq!(shown.len(), MOST - 4, "{shown:?}");
    assert_eq!(shown.last().unwrap(), "/菜单 test 二/第4/42");
    assert_eq!(next(), (long(&[third]), 42));
    // Should this be more one day, `MOST_FILES` and what the person is told are to be changed.
    assert!(menu(&many, None).is_empty());

    drop(here);
    assert!(menu(std::slice::from_ref(&small), None).is_empty());
    assert!(!is_there("FinalTools.MenuTest"));
    assert!(!is_there(r"CLSID\{5b1f1c0e-7f0a-4c6e-9a51-3f7e2b8c4d11}"));
    assert!(!is_there(r"SystemFileAssociations\.ftmenua"));
    assert!(!is_there(r"SystemFileAssociations\.ftmenuc"));
    assert!(!is_there(
        r"SystemFileAssociations\.ftmenub\shell\FinalTools.MenuTest"
    ));
    assert!(is_there(r"SystemFileAssociations\.ftmenub\shell\Other"));
    let theirs = r"HKCU\Software\Classes\SystemFileAssociations\.ftmenub";
    assert!(reg(&["delete", theirs, "/f"]));
    std::fs::remove_dir_all(&folder).unwrap();
}
