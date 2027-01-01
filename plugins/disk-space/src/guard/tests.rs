//! Made-up places: nothing here is looked up on the disk.

use super::*;

fn paths(all: &[&str]) -> Vec<PathBuf> {
    all.iter().map(PathBuf::from).collect()
}

/// A usual computer. 文档 was moved into a folder on D:, 音乐 to a drive of its own.
fn places() -> Places {
    Places {
        windows: paths(&[r"C:\Windows"]),
        programs: paths(&[r"C:\Program Files", r"C:\Program Files (x86)"]),
        program_data: paths(&[r"C:\ProgramData"]),
        local: paths(&[r"C:\Users\me\AppData\Local"]),
        local_low: paths(&[r"C:\Users\me\AppData\LocalLow"]),
        roaming: paths(&[r"C:\Users\me\AppData\Roaming"]),
        temp: paths(&[r"C:\Users\me\AppData\Local\Temp"]),
        profiles: Some(r"C:\Users".into()),
        profile: Some(r"C:\Users\me".into()),
        personal: paths(&[
            r"C:\Users\me\Desktop",
            r"C:\Users\me\Downloads",
            r"C:\Users\me\OneDrive",
            r"D:\Mine\家\文档",
            r"E:\",
            r"F:\OneDrive - Contoso",
        ]),
        own: paths(&[r"C:\Users\me\AppData\Local\FinalTools", r"G:\Tools\own"]),
    }
}

fn told(path: &str) -> Verdict {
    verdict(Path::new(path), &places())
}

fn all_never(why: &str, paths: &[&str]) {
    for path in paths {
        match told(path) {
            Verdict::Never(told) => assert_eq!(told, why, "{path}"),
            told => panic!("{path}: {told:?}"),
        }
    }
}

fn all_careful(why: &str, paths: &[&str]) {
    for path in paths {
        match told(path) {
            Verdict::Careful(told) => assert_eq!(told, why, "{path}"),
            told => panic!("{path}: {told:?}"),
        }
    }
}

fn all_allowed(paths: &[&str]) {
    for path in paths {
        assert_eq!(told(path), Verdict::Allowed, "{path}");
    }
}

#[test]
fn only_a_whole_path_on_a_drive_may_go() {
    all_never(
        NOT_A_PATH,
        &[
            "",
            "a",
            r"a\b",
            "C:",
            "C:a",
            r"\a",
            r"\\?\C:",
            r"\\.\C:\a",
            r"\\.\PhysicalDrive0",
            r"\\?\Volume{0-1}\a",
            r"\\?\GLOBALROOT\Device\HarddiskVolume1\a",
            r"\??\C:\a",
            r"CD:\a",
            r"文:\a",
            r"C:\a\..\Windows",
            r"C:\a\..",
            r"C:\..\a",
            "C:/a/../b",
        ],
    );
    all_never(
        NETWORK,
        &[
            r"\\server\share",
            r"\\server\share\a\b",
            r"\\localhost\C$\Windows",
            "//server/share/a",
            r"\\?\UNC\server\share\a",
            r"\\?\unc\server\share",
        ],
    );
    all_never(
        DRIVE,
        &[r"C:\", "D:/", r"\\?\Z:\", r"C:\\", r"C:\.", r"c:\.\\"],
    );
}

#[test]
fn names_explorer_would_take_for_another_are_never() {
    all_never(
        BAD_NAME,
        &[
            // The dot and the space are cut off: this would be the folder of Windows.
            r"D:\x.",
            r"D:\x \y",
            r"C:\Windows.",
            r"D:\...",
            r"D:\a.txt:stream",
            r"D:\a*",
            r"D:\a?",
            "D:\\a\u{1}",
            r"D:\nul",
            r"D:\Com1",
            r"D:\lpt¹",
            r"D:\aux\a",
        ],
    );
    all_allowed(&[r"D:\aux.h", r"D:\com", r"D:\com10", r"D:\nul.txt", r"D:\.x"]);
}

#[test]
fn a_name_that_is_no_text_is_never() {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    let mut name: Vec<u16> = r"D:\a".encode_utf16().collect();
    name.push(0xD800);
    let path = PathBuf::from(OsString::from_wide(&name));
    assert_eq!(verdict(&path, &places()), Verdict::Never(BAD_NAME));
}

#[test]
fn every_way_to_write_a_place_is_the_place() {
    all_never(
        WINDOWS,
        &[
            r"C:\Windows",
            r"c:\windows",
            r"C:\WINDOWS\",
            r"C:\Windows\\",
            "C:/Windows",
            "C:/Windows/System32/",
            r"\\?\C:\Windows",
            r"\\?\c:\WINDOWS\System32\drivers",
            r"C:\.\Windows\.\explorer.exe",
        ],
    );
    // Whole names: this one only begins like it.
    all_allowed(&[r"C:\WindowsBackup", r"C:\Win", r"C:\Users\me\Desktop2"]);
    // Letters of other languages too.
    let mut places = places();
    places.personal = paths(&[r"D:\Été\straße"]);
    for path in [r"D:\été\STRAßE", r"D:\ÉTÉ"] {
        let told = verdict(Path::new(path), &places);
        assert!(matches!(told, Verdict::Never(_)), "{path}: {told:?}");
    }
}

#[test]
fn what_windows_needs_at_the_root_of_a_drive_is_never() {
    all_never(
        WINDOWS,
        &[
            r"C:\System Volume Information",
            r"C:\System Volume Information\a",
            r"D:\$RECYCLE.BIN",
            r"D:\$Recycle.Bin\S-1-5-21\$R123",
            r"C:\Recovery\WindowsRE",
            r"C:\Boot\BCD",
            r"C:\EFI",
            r"C:\$WinREAgent\a",
            r"C:\$SysReset",
            r"C:\$Extend",
            r"C:\$MFT",
            r"C:\Documents and Settings",
            r"C:\Config.Msi\a.rbf",
            // Another Windows.
            r"D:\Windows\System32",
        ],
    );
    all_never(
        WINDOWS_FILE,
        &[
            r"C:\bootmgr",
            r"C:\bootmgr.efi",
            r"C:\BOOTNXT",
            r"C:\pagefile.sys",
            r"D:\PageFile.sys",
            r"C:\hiberfil.sys",
            r"C:\swapfile.sys",
            r"C:\DumpStack.log",
            r"C:\DumpStack.log.tmp",
        ],
    );
    all_never(
        STORE_APPS,
        &[r"D:\WindowsApps", r"D:\WindowsApps\a", r"D:\WpSystem"],
    );
    all_careful(
        OLD_WINDOWS,
        &[
            r"C:\Windows.old",
            r"C:\Windows.old\Users\me\Desktop",
            r"C:\Windows.old.000",
            r"C:\$Windows.~BT",
            r"C:\$GetCurrent",
        ],
    );
    all_careful(BY_WINDOWS, &[r"C:\PerfLogs", r"C:\inetpub\wwwroot"]);
    // Deeper they are only names.
    all_allowed(&[
        r"D:\old\Boot",
        r"D:\old\pagefile.sys",
        r"D:\code\efi",
        r"D:\code\Windows",
        r"D:\code\$x",
    ]);
    // Except these: a drive may be in a folder.
    all_never(
        WINDOWS,
        &[
            r"C:\mount\$RECYCLE.BIN\S-1-5-21\$R1",
            r"D:\a\b\system volume information",
        ],
    );
    all_careful(
        BACKUP,
        &[r"D:\WindowsImageBackup", r"D:\FileHistory\me\PC\Data"],
    );
}

#[test]
fn a_registry_is_never_wherever_it_is() {
    all_never(
        ACCOUNT,
        &[
            r"C:\Users\me\NTUSER.DAT",
            r"C:\Users\me\ntuser.dat.LOG1",
            r"C:\Users\me\NTUSER.DAT{1-2}.TM.blf",
            r"C:\Users\me\ntuser.ini",
            r"C:\Users\me\AppData\Local\Microsoft\Windows\UsrClass.dat",
            r"C:\Users\me\AppData\Local\Microsoft\Windows\UsrClass.dat.LOG2",
            r"D:\Users\old\NTUSER.DAT",
        ],
    );
}

#[test]
fn programs_go_with_care_and_never_all_at_once() {
    all_never(
        ALL_PROGRAMS,
        &[
            r"C:\Program Files",
            r"C:\program files (x86)\",
            r"C:\Program Files\Common Files",
            // Where another drive has them.
            r"D:\Program Files",
        ],
    );
    all_never(
        STORE_APPS,
        &[
            r"C:\Program Files\WindowsApps",
            r"C:\Program Files\WindowsApps\Microsoft.Paint_1",
            r"D:\Program Files\ModifiableWindowsApps",
        ],
    );
    all_never(
        WINDOWS_PART,
        &[
            r"C:\Program Files\Windows Defender",
            r"C:\Program Files (x86)\Internet Explorer\iexplore.exe",
            r"C:\Program Files\WindowsPowerShell\Modules",
        ],
    );
    all_careful(
        PROGRAM,
        &[
            r"C:\Program Files\7-Zip",
            r"C:\Program Files\7-Zip\Lang\de.txt",
            r"C:\Program Files (x86)\Common Files\Adobe",
            r"C:\Program Files\Windows Kits\10",
            r"D:\Program Files\Game",
            r"C:\Users\me\AppData\Local\Programs\Python",
        ],
    );
    all_careful(
        GAME,
        &[
            r"D:\SteamLibrary",
            r"D:\SteamLibrary\steamapps\common\Game",
            r"C:\Games\Steam\steamapps",
            r"D:\XboxGames\a",
        ],
    );
}

#[test]
fn data_all_programs_share_goes_with_care() {
    all_never(
        ALL_DATA,
        &[
            r"C:\ProgramData",
            r"C:\ProgramData\Microsoft",
            r"C:\ProgramData\Packages",
        ],
    );
    all_never(
        WINDOWS_PART,
        &[
            r"C:\ProgramData\Microsoft\Windows",
            r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\a.lnk",
            r"C:\ProgramData\Microsoft\Crypto\RSA",
            r"C:\ProgramData\USOPrivate",
        ],
    );
    all_careful(
        SHARED_DATA,
        &[
            r"C:\ProgramData\Adobe",
            r"C:\ProgramData\Microsoft\VisualStudio",
        ],
    );
    all_careful(
        INSTALLERS,
        &[
            r"C:\ProgramData\Package Cache\{1}",
            r"C:\Users\me\AppData\Local\Package Cache",
        ],
    );
}

#[test]
fn profiles_are_never_and_those_of_others_not_even_in_part() {
    all_never(ALL_PROFILES, &[r"C:\Users"]);
    all_never(
        A_PROFILE,
        &[
            r"C:\Users\me",
            r"C:\users\ME\",
            r"C:\Users\you",
            r"C:\Users\Public",
            r"C:\Users\Default",
        ],
    );
    all_never(
        OTHERS,
        &[
            r"C:\Users\you\Downloads\a.zip",
            r"C:\Users\Default\AppData",
            // It only begins like the person's own.
            r"C:\Users\me2\a",
        ],
    );
    all_never(PERSONAL, &[r"C:\Users\Public\Documents"]);
    all_careful(
        PUBLIC,
        &[r"C:\Users\Public\Documents\a", r"C:\Users\Public\b"],
    );
    // Where nobody knows whose profile is whose, all are another's.
    let mut unknown = places();
    unknown.profile = None;
    assert_eq!(
        verdict(Path::new(r"C:\Users\me\Downloads\a"), &unknown),
        Verdict::Never(OTHERS)
    );
}

#[test]
fn personal_folders_stay_and_what_is_in_them_may_go() {
    all_never(
        PERSONAL,
        &[
            r"C:\Users\me\Desktop",
            r"c:\users\me\downloads\",
            r"C:\Users\me\OneDrive",
            r"D:\mine\家\文档",
        ],
    );
    all_allowed(&[
        r"C:\Users\me\Desktop\a",
        r"C:\Users\me\Downloads\setup.exe",
        r"C:\Users\me\projects",
        r"D:\Mine\家\文档\旧",
        r"D:\Mine\other",
        // A personal folder that is a whole drive.
        r"E:\music",
    ]);
    all_careful(
        CLOUD,
        &[
            r"C:\Users\me\OneDrive\a",
            r"C:\Users\me\OneDrive - Contoso",
            r"F:\OneDrive - Contoso\a",
            r"C:\Users\me\Dropbox\a",
            r"C:\Users\me\iCloudDrive\a",
            r"D:\Dropbox (Work)\a",
            r"D:\坚果云\a",
        ],
    );
    all_careful(DOT, &[r"C:\Users\me\.ssh", r"C:\Users\me\.cargo\registry"]);
}

#[test]
fn a_folder_with_a_protected_one_in_it_is_never() {
    all_never(HOLDS, &[r"D:\Mine", r"D:\Mine\家", r"G:\Tools"]);
    // Everything that is a place, in turn, some folders down.
    let deep = PathBuf::from(r"H:\a\b\c");
    let only: [fn(&mut Places, PathBuf); 11] = [
        |p, at| p.windows = vec![at],
        |p, at| p.programs = vec![at],
        |p, at| p.program_data = vec![at],
        |p, at| p.local = vec![at],
        |p, at| p.local_low = vec![at],
        |p, at| p.roaming = vec![at],
        |p, at| p.temp = vec![at],
        |p, at| p.profiles = Some(at),
        |p, at| p.profile = Some(at),
        |p, at| p.personal = vec![at],
        |p, at| p.own = vec![at],
    ];
    for (i, set) in only.into_iter().enumerate() {
        let mut places = Places::default();
        set(&mut places, deep.clone());
        for path in [r"H:\a\b\c", r"H:\a\b", r"H:\A", r"H:\"] {
            let told = verdict(Path::new(path), &places);
            assert!(matches!(told, Verdict::Never(_)), "{i} {path}: {told:?}");
        }
        for path in [r"H:\a\b\cc", r"H:\a\bb", r"I:\a"] {
            let told = verdict(Path::new(path), &places);
            assert_eq!(told, Verdict::Allowed, "{i} {path}");
        }
    }
}

#[test]
fn finaltools_does_not_delete_itself() {
    all_never(
        OWN,
        &[
            r"C:\Users\me\AppData\Local\FinalTools",
            r"C:\Users\me\AppData\Local\FinalTools\launcher\plugin-data\disk-space",
            r"G:\tools\OWN\a.exe",
        ],
    );
}

#[test]
fn the_folders_of_app_data_stay_and_their_contents_go_with_care() {
    all_never(
        ALL_DATA,
        &[
            r"C:\Users\me\AppData",
            r"C:\Users\me\appdata\local\",
            r"C:\Users\me\AppData\LocalLow",
            r"C:\Users\me\AppData\Roaming",
            r"C:\Users\me\AppData\Local\Temp",
            r"C:\Users\me\AppData\Local\Packages",
            r"C:\Users\me\AppData\Local\Programs",
            r"C:\Users\me\AppData\Local\Microsoft",
            r"C:\Users\me\AppData\Local\Microsoft\Windows",
            r"C:\Users\me\AppData\Roaming\Microsoft\Windows\Start Menu",
        ],
    );
    all_never(
        KEYS,
        &[
            r"C:\Users\me\AppData\Roaming\Microsoft\Protect",
            r"C:\Users\me\AppData\Roaming\Microsoft\Crypto\RSA\a",
            r"C:\Users\me\AppData\Local\Microsoft\Credentials\a",
        ],
    );
    all_never(
        STORE_APPS,
        &[r"C:\Users\me\AppData\Local\Microsoft\WindowsApps"],
    );
    all_careful(
        DATA,
        &[
            r"C:\Users\me\AppData\Roaming\Code",
            r"C:\Users\me\AppData\Local\Google\Chrome\User Data",
            r"C:\Users\me\AppData\Local\Packages\Ubuntu\LocalState\ext4.vhdx",
            r"C:\Users\me\AppData\LocalLow\Studio\Game",
            r"C:\Users\me\AppData\Local\Microsoft\Edge",
            r"C:\Users\me\AppData\Local\OneDrive",
            r"D:\backup\AppData\Roaming\x",
        ],
    );
    all_careful(
        CACHE,
        &[
            r"C:\Users\me\AppData\Local\Google\Chrome\User Data\Default\Cache",
            r"C:\Users\me\AppData\Roaming\Code\Code Cache\js",
        ],
    );
    all_allowed(&[
        r"C:\Users\me\AppData\Local\Temp\a",
        r"C:\Users\me\AppData\Local\Temp\a\Cache",
        r"C:\Users\me\AppData\Local\CrashDumps",
        r"C:\Users\me\AppData\Local\CrashDumps\a.dmp",
        r"C:\Users\me\AppData\Local\D3DSCache",
    ]);
}

/// As a link or Windows' settings leave them: the usual places still name them, and the real ones are elsewhere.
#[test]
fn folders_that_were_moved_are_protected_where_they_are_now() {
    let mut moved = places();
    moved.local.push(r"D:\L".into());
    moved.local_low.push(r"D:\AppData\LocalLow".into());
    moved.roaming.push(r"D:\Roam2".into());
    moved.roaming.push(r"D:\AppData\Roaming".into());
    moved.temp.push(r"D:\T".into());
    moved.program_data.push(r"D:\PD".into());
    moved.programs.push(r"D:\Apps\PF".into());
    let told = |path: &str| verdict(Path::new(path), &moved);
    for (why, path) in [
        (ALL_DATA, r"D:\L"),
        (ALL_DATA, r"D:\Roam2"),
        (ALL_DATA, r"d:\appdata\roaming\"),
        (ALL_DATA, r"D:\AppData\LocalLow"),
        (HOLDS, r"D:\AppData"),
        (ALL_DATA, r"D:\T"),
        (ALL_DATA, r"D:\L\Packages"),
        (ALL_DATA, r"D:\Roam2\Microsoft"),
        (ALL_DATA, r"D:\Roam2\Microsoft\Windows\Start Menu"),
        (KEYS, r"D:\Roam2\Microsoft\Protect\S-1"),
        (KEYS, r"D:\Roam2\Microsoft\SystemCertificates"),
        (KEYS, r"D:\AppData\Roaming\Microsoft\Credentials"),
        (KEYS, r"D:\L\Microsoft\Vault"),
        (STORE_APPS, r"D:\L\Microsoft\WindowsApps"),
        (ACCOUNT, r"D:\L\Microsoft\Windows\UsrClass.dat"),
        (ALL_DATA, r"D:\PD"),
        (WINDOWS_PART, r"D:\PD\Microsoft\Crypto"),
        (ALL_PROGRAMS, r"D:\Apps\PF"),
        (HOLDS, r"D:\Apps"),
        (STORE_APPS, r"D:\Apps\PF\WindowsApps\a"),
        // Where they were, the link stays.
        (ALL_DATA, r"C:\Users\me\AppData\Roaming"),
    ] {
        assert_eq!(told(path), Verdict::Never(why), "{path}");
    }
    for (why, path) in [
        (DATA, r"D:\Roam2\Code"),
        (CACHE, r"D:\Roam2\Code\Cache"),
        (PROGRAM, r"D:\L\Programs\Python"),
        (SHARED_DATA, r"D:\PD\Adobe"),
        (PROGRAM, r"D:\Apps\PF\7-Zip"),
    ] {
        assert_eq!(told(path), Verdict::Careful(why), "{path}");
    }
    // One in another: what is there belongs to the one that is nearer.
    moved.roaming.push(r"D:\L\Roam".into());
    let told = |path: &str| verdict(Path::new(path), &moved);
    for (why, path) in [
        (ALL_DATA, r"D:\L\Roam"),
        (KEYS, r"D:\L\Roam\Microsoft\Protect"),
        (KEYS, r"D:\L\Microsoft\Vault"),
    ] {
        assert_eq!(told(path), Verdict::Never(why), "{path}");
    }
    for path in [r"D:\L\Temp\a", r"D:\L\CrashDumps", r"D:\T\a", r"D:\Ta"] {
        assert_eq!(told(path), Verdict::Allowed, "{path}");
    }
}

#[test]
fn a_git_folder_goes_with_care() {
    all_careful(
        GIT,
        &[
            r"D:\code\a\.git",
            r"D:\code\a\.git\objects\pack",
            r"C:\Users\me\projects\a\.GIT",
        ],
    );
    all_allowed(&[r"D:\code\a", r"D:\code\a\.gitignore"]);
}

#[test]
fn another_drive_s_profiles_go_with_care() {
    all_careful(OTHER_USERS, &[r"D:\Users", r"D:\Users\old"]);
    all_allowed(&[r"D:\Users\old\a"]);
    // The profiles were moved, and these stayed.
    let mut moved = places();
    moved.profiles = Some(r"D:\Users".into());
    moved.profile = Some(r"D:\Users\me".into());
    for path in [
        r"C:\Users\you",
        r"C:\Users\you\Documents",
        r"C:\Users\you\Documents\a",
        r"C:\Users\Public\Documents",
    ] {
        let told = verdict(Path::new(path), &moved);
        assert_eq!(told, Verdict::Careful(OTHER_USERS), "{path}");
    }
    let told = |path: &str| verdict(Path::new(path), &moved);
    assert_eq!(told(r"D:\Users\you\a"), Verdict::Never(OTHERS));
    assert_eq!(told(r"D:\Users\me\a"), Verdict::Allowed);
}

/// Nothing is known of the computer: what has its usual name is protected all the same.
#[test]
fn without_any_place_windows_is_still_protected() {
    for path in [
        r"C:\Windows",
        r"C:\Program Files",
        r"C:\ProgramData",
        r"C:\",
    ] {
        let told = verdict(Path::new(path), &Places::default());
        assert!(matches!(told, Verdict::Never(_)), "{path}: {told:?}");
    }
}

#[test]
fn a_place_that_is_no_path_protects_nothing_and_breaks_nothing() {
    let places = Places {
        windows: paths(&["", r"\\server\share", "Windows"]),
        ..Places::default()
    };
    assert_eq!(verdict(Path::new(r"D:\a"), &places), Verdict::Allowed);
}
