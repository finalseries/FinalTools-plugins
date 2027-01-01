//! Only on what the tests make themselves, in a folder of their own. What goes to the person's recycle bin is tiny, and
//! taken out of it again by the place it says it has.

use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use windows::core::PCWSTR;
use windows::Win32::Storage::CloudFilters::{
    CfCreatePlaceholders, CfRegisterSyncRoot, CfUnregisterSyncRoot, CF_CREATE_FLAG_STOP_ON_ERROR,
    CF_HYDRATION_POLICY_FULL, CF_PLACEHOLDER_CREATE_FLAG_MARK_IN_SYNC, CF_PLACEHOLDER_CREATE_INFO,
    CF_POPULATION_POLICY_ALWAYS_FULL, CF_REGISTER_FLAG_NONE, CF_SYNC_POLICIES,
    CF_SYNC_REGISTRATION,
};

use super::*;

/// A folder of this test's own, gone when it ends.
struct Own(PathBuf);

impl Own {
    fn new() -> Own {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "disk-space-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        fs::create_dir(&path).unwrap();
        // The folder for temporary files has a short name on some computers.
        Own(real_path(&path).unwrap())
    }

    /// A folder with two files, one of them deeper.
    fn folder(&self, name: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir_all(path.join("sub")).unwrap();
        fs::write(path.join("a.txt"), "a").unwrap();
        fs::write(path.join(r"sub\b.txt"), "b").unwrap();
        path
    }

    /// A junction, which needs no rights.
    fn junction(&self, name: &str, to: &Path) -> PathBuf {
        let path = self.0.join(name);
        let mut command = Command::new("cmd");
        let made = command.args(["/c", "mklink", "/J"]).arg(&path).arg(to);
        assert!(made.output().unwrap().status.success());
        path
    }
}

impl Drop for Own {
    fn drop(&mut self) {
        // The long form, for the long paths. It follows no links.
        let _ = fs::remove_dir_all(Parts::of(&self.0).unwrap().verbatim());
    }
}

fn is_whole(folder: &Path) -> bool {
    fs::read(folder.join("a.txt")).is_ok_and(|a| a == b"a")
        && fs::read(folder.join(r"sub\b.txt")).is_ok_and(|b| b == b"b")
}

fn put(path: &Path) -> (Binned, Option<PathBuf>) {
    let seen = Windows.seen(path).unwrap();
    let (how, bin) = on_a_thread(|| put_in_bin(path, &seen, None)).unwrap();
    (how, bin.map(|at| at.path()))
}

/// As the panel does it for what is there now. Only for what stays.
fn try_to_put(path: &Path) -> Binned {
    stays(path, &Windows.seen(path).unwrap_or_default())
}

/// For what has to stay. Where it does not, it is taken out of the person's bin before the test fails.
fn stays(path: &Path, seen: &Seen) -> Binned {
    let (how, bin) = on_a_thread(|| put_in_bin(path, seen, None)).unwrap();
    if let Some(bin) = bin {
        take_out(&bin.path());
    }
    how
}

/// Takes one thing out of the bin: the place is what [`put`] said, and its name there is one of the bin's.
fn take_out(bin: &Path) {
    let name = bin.file_name().unwrap().to_str().unwrap();
    assert!(name.starts_with("$R") && bin.iter().count() == 5, "{bin:?}");
    let about = fs::symlink_metadata(bin).unwrap();
    if about.is_dir() {
        fs::remove_dir_all(bin).unwrap();
    } else if about.is_symlink() {
        fs::remove_dir(bin).unwrap();
    } else {
        fs::remove_file(bin).unwrap();
    }
    // Its record there.
    let _ = fs::remove_file(bin.with_file_name(name.replacen("$R", "$I", 1)));
}

/// With a path as somebody would write it: other letters, and a slash.
#[test]
fn a_folder_goes_to_the_recycle_bin_whole() {
    let own = Own::new();
    let folder = own.folder("磁盘空间 test 文件夹");
    let asked = folder.to_str().unwrap().replace('\\', "/").to_uppercase();
    assert_eq!(Windows.verdict(Path::new(&asked)), Verdict::Allowed);
    let (how, bin) = put(Path::new(&asked));
    assert_eq!(how, Binned::Done);
    let bin = bin.unwrap();
    assert!(!folder.exists() && is_whole(&bin));
    take_out(&bin);
    assert_eq!(try_to_put(&folder), Binned::Gone);
}

#[test]
fn only_the_link_goes_and_not_what_it_leads_to() {
    let own = Own::new();
    let target = own.folder("target");
    let link = own.junction("link", &target);
    // Behind the link it is another place than the one asked about.
    assert_eq!(try_to_put(&link.join("a.txt")), Binned::Changed);
    let (how, bin) = put(&link);
    assert_eq!(how, Binned::Done);
    assert!(fs::symlink_metadata(&link).is_err() && is_whole(&target));
    take_out(&bin.unwrap());
    assert!(is_whole(&target));
}

#[test]
fn a_folder_in_use_stays_whole() {
    let own = Own::new();
    let folder = own.folder("used");
    let used = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(folder.join(r"sub\b.txt"))
        .unwrap();
    assert_eq!(try_to_put(&folder), Binned::Refused);
    assert_eq!(try_to_put(&folder.join(r"sub\b.txt")), Binned::Refused);
    drop(used);
    assert!(is_whole(&folder));
}

/// The answer for what another program just looks at.
#[test]
fn a_thing_in_use_for_a_moment_is_waited_for() {
    let own = Own::new();
    let file = own.folder("moment").join("a.txt");
    let used = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(&file)
        .unwrap();
    let other = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        drop(used);
    });
    let (how, bin) = put(&file);
    other.join().unwrap();
    assert_eq!(how, Binned::Done);
    take_out(&bin.unwrap());
}

/// Somebody has it open and writes to it while it is waited for.
#[test]
fn what_is_written_to_meanwhile_stays() {
    let own = Own::new();
    let file = own.folder("moment").join("a.txt");
    let seen = Windows.seen(&file).unwrap();
    let mut used = OpenOptions::new()
        .append(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(&file)
        .unwrap();
    let other = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        std::io::Write::write_all(&mut used, b" new").unwrap();
    });
    let how = stays(&file, &seen);
    other.join().unwrap();
    assert_eq!(how, Binned::Changed);
    assert_eq!(fs::read(&file).unwrap(), b"a new");
}

/// Its writer would let it be moved, as programs do with their logs, and what is written next would go along.
#[test]
fn what_somebody_is_writing_to_stays() {
    let own = Own::new();
    let file = own.folder("log").join("a.txt");
    let seen = Windows.seen(&file).unwrap();
    let mut used = OpenOptions::new().append(true).open(&file).unwrap();
    assert_eq!(stays(&file, &seen), Binned::Refused);
    std::io::Write::write_all(&mut used, b" new").unwrap();
    drop(used);
    assert_eq!(fs::read(&file).unwrap(), b"a new");
}

/// From the last look at it until it is moved.
#[test]
fn nobody_writes_to_what_is_held() {
    let own = Own::new();
    let file = own.folder("held").join("a.txt");
    let write = || OpenOptions::new().append(true).open(&file);
    let held = hold(&Parts::of(&file).unwrap()).unwrap();
    let in_use = Some(ERROR_SHARING_VIOLATION.0 as i32);
    assert_eq!(write().unwrap_err().raw_os_error(), in_use);
    assert_eq!(fs::read(&file).unwrap(), b"a");
    drop(held);
    write().unwrap();
}

/// The one Windows deletes for good when `IFileOperation` is asked to recycle it. The file is empty and says that it is
/// 15 TB, more than any bin takes.
#[test]
fn what_is_too_large_for_the_bin_stays() {
    let own = Own::new();
    let folder = own.folder("large");
    let large = folder.join("large.bin");
    File::create(&large).unwrap();
    let mut command = Command::new("fsutil");
    let sparse = command.args(["sparse", "setflag"]).arg(&large).output();
    assert!(sparse.unwrap().status.success());
    let file = OpenOptions::new().write(true).open(&large).unwrap();
    file.set_len(15 << 40).unwrap();
    drop(file);
    assert_eq!(try_to_put(&large), Binned::WouldDelete);
    assert_eq!(fs::metadata(&large).unwrap().len(), 15 << 40);
    assert_eq!(try_to_put(&folder), Binned::WouldDelete);
    assert!(is_whole(&folder) && large.exists());
}

#[test]
fn a_path_too_long_for_the_bin_stays() {
    let own = Own::new();
    let deep = own.0.join("d".repeat(150)).join("e".repeat(150));
    let long = Parts::of(&deep).unwrap().verbatim();
    fs::create_dir_all(&long).unwrap();
    fs::write(long.join("a.txt"), "a").unwrap();
    assert_eq!(Windows.verdict(&deep), Verdict::Allowed);
    assert_eq!(try_to_put(&deep), Binned::WouldDelete);
    assert_eq!(fs::read(long.join("a.txt")).unwrap(), b"a");
}

/// Asked, not tried: each of these stops before anything is moved, and the last ones are this test's own.
#[test]
fn what_the_guard_forbids_is_refused_by_its_real_path() {
    let own = Own::new();
    let places = Places {
        windows: vec![own.0.join("system")],
        personal: vec![own.0.join(r"box\mine")],
        ..Places::default()
    };
    fs::create_dir_all(own.0.join(r"system\32")).unwrap();
    fs::create_dir_all(own.0.join(r"box\mine")).unwrap();
    let way = own.junction("way", &own.0.join("system"));
    let judged = |path: &Path| {
        let asked = Parts::of(path).unwrap();
        let itself = FILE_FLAG_OPEN_REPARSE_POINT.0;
        let file = open(&asked, FILE_READ_ATTRIBUTES.0, itself).unwrap();
        judge(&file, &place(&file).unwrap(), &places)
    };
    assert!(matches!(judged(&way.join("32")), Verdict::Never(_)));
    assert!(matches!(judged(&own.0.join("box")), Verdict::Never(_)));
    // The link itself is only a link.
    assert!(!matches!(judged(&way), Verdict::Never(_)));

    // A name that ends with a dot, which the shell would take for the one without.
    let dotted = own.0.join("box.");
    let long = format!(r"\\?\{}", dotted.display());
    fs::create_dir(&long).unwrap();
    assert!(matches!(Windows.verdict(&dotted), Verdict::Never(_)));
    assert_eq!(try_to_put(&dotted), Binned::Refused);
    assert!(fs::exists(&long).unwrap() && own.0.join("box").exists());
}

/// Nothing of Windows is changed.
#[test]
fn windows_own_links_and_folders_are_never() {
    let root = std::env::var_os("SystemRoot").unwrap();
    let home = PathBuf::from(std::env::var_os("USERPROFILE").unwrap());
    let drive = Path::new(&root).parent().unwrap();
    let paths = [
        PathBuf::from(&root),
        drive.to_owned(),
        drive.join("Documents and Settings"),
        drive.join("PROGRA~1"),
        drive.join(r"Documents and Settings\All Users"),
        home.clone(),
        home.join("Application Data"),
        PathBuf::from(r"\\localhost\C$\Windows"),
        PathBuf::from("a"),
    ];
    for path in paths {
        let told = Windows.verdict(&path);
        assert!(matches!(told, Verdict::Never(_)), "{path:?}: {told:?}");
    }
    // Nobody may look at this one, and the reason is still the right one.
    let hidden = drive.join("System Volume Information");
    assert_ne!(Windows.verdict(&hidden), Verdict::Never(UNSURE));
    // By its long name: what is not there is judged by its name alone.
    let own = Own::new();
    assert_eq!(Windows.verdict(&own.0.join("none")), Verdict::Never(UNSURE));
}

#[test]
fn a_thing_that_was_replaced_is_noticed() {
    let own = Own::new();
    let folder = own.folder("one");
    let at = Parts::of(&folder).unwrap();
    let file = open(&at, FILE_READ_ATTRIBUTES.0, 0).unwrap();
    let seen = Windows.seen(&folder).unwrap();
    assert!(is_still(&file, &at));
    fs::rename(&folder, own.0.join("moved")).unwrap();
    assert!(!is_still(&file, &at));
    assert_eq!(stays(&folder, &seen), Binned::Gone);
    own.folder("one");
    assert!(!is_still(&file, &at));
    assert_eq!(stays(&folder, &seen), Binned::Changed);
    let sent = on_a_thread(|| send(&seen, &at)).unwrap();
    assert_eq!(sent.unwrap_err().code(), E_CHANGED_STATE);
    // A link where the folder was.
    fs::rename(&folder, own.0.join("two")).unwrap();
    own.junction("one", &own.0.join("two"));
    assert_eq!(stays(&folder, &seen), Binned::Changed);
    assert!(is_whole(&own.0.join("two")));
    assert_eq!(stays(&folder, &Seen::default()), Binned::Changed);
}

#[test]
fn a_file_is_another_when_it_was_written_to_and_a_folder_is_not() {
    let own = Own::new();
    let folder = own.folder("one");
    let file = folder.join("a.txt");
    let (whole, seen) = (Windows.seen(&folder), Windows.seen(&file).unwrap());
    assert_eq!(Windows.seen(&file), Some(seen.clone()));
    fs::write(&file, "longer").unwrap();
    assert_eq!(stays(&file, &seen), Binned::Changed);
    // As long as it was, and written later.
    fs::write(&file, "b").unwrap();
    let time = std::time::SystemTime::now() + Duration::from_secs(5);
    let written = OpenOptions::new().write(true).open(&file).unwrap();
    written.set_modified(time).unwrap();
    drop(written);
    assert_eq!(stays(&file, &seen), Binned::Changed);
    fs::write(folder.join("new"), "").unwrap();
    assert!(whole.is_some() && Windows.seen(&folder) == whole);
    assert_eq!(Windows.seen(&own.0.join("none")), None);
    assert_eq!(Windows.seen(Path::new(r"\\server\share\a")), None);
}

#[test]
fn a_file_with_another_name_says_so() {
    let own = Own::new();
    let file = own.folder("one").join("a.txt");
    assert!(!Windows.seen(&file).unwrap().is_shared());
    match fs::hard_link(&file, own.0.join("again")) {
        Ok(()) => assert!(Windows.seen(&file).unwrap().is_shared()),
        // Some file systems have no such thing: "incorrect function" and "not supported".
        Err(e) => assert!(matches!(e.raw_os_error(), Some(1 | 50)), "{e}"),
    }
}

fn opened(path: &Path) -> (File, Parts) {
    let at = Parts::of(path).unwrap();
    let access = FILE_READ_ATTRIBUTES.0 | DELETE.0;
    (open(&at, access, ITSELF).unwrap(), at)
}

/// Deleted behind the back of the shell, as `DeleteFile` and `RemoveDirectory` do it now.
#[test]
fn what_was_deleted_for_good_is_told_so() {
    let own = Own::new();
    let folder = own.folder("one");
    let file = folder.join("a.txt");
    let changed = || Err(E_CHANGED_STATE.into());
    for sent in [Ok(()), Err(Error::from(ERROR_ACCESS_DENIED))] {
        fs::write(&file, "a").unwrap();
        let (held, at) = opened(&file);
        fs::remove_file(&file).unwrap();
        assert_eq!(what_became(&held, &at, sent).0, Binned::Deleted);
        assert!(!file.exists());
    }
    // Another took its place since.
    fs::write(&file, "a").unwrap();
    let (held, at) = opened(&file);
    fs::remove_file(&file).unwrap();
    fs::write(&file, "other").unwrap();
    assert_eq!(what_became(&held, &at, Ok(())).0, Binned::Deleted);
    // Before the shell was asked.
    let (held, at) = opened(&file);
    fs::remove_file(&file).unwrap();
    assert_eq!(what_became(&held, &at, changed()).0, Binned::Gone);

    let empty = own.0.join("empty");
    fs::create_dir(&empty).unwrap();
    let (held, at) = opened(&empty);
    fs::remove_dir(&empty).unwrap();
    assert_eq!(what_became(&held, &at, Ok(())).0, Binned::Deleted);
    // A folder of somebody's own that has the bin's name is none.
    fs::write(&file, "a").unwrap();
    let (held, at) = opened(&file);
    let own_bin = own.0.join(r"$Recycle.Bin\S-1-5-21");
    fs::create_dir_all(&own_bin).unwrap();
    fs::rename(&file, own_bin.join("$R1.txt")).unwrap();
    assert_eq!(what_became(&held, &at, changed()).0, Binned::Changed);
    // Moved away is not deleted.
    let (held, at) = opened(&folder);
    fs::rename(&folder, own.0.join("away")).unwrap();
    assert_eq!(what_became(&held, &at, Ok(())).0, Binned::Changed);
}

/// The older way to delete, which the shell still uses: the name stays until the last one closes the file.
#[test]
fn a_deletion_that_waits_is_called_off() {
    let own = Own::new();
    let path = own.folder("kept").join("a.txt");
    let (file, at) = opened(&path);
    assert!(!is_doomed(&file));
    let doomed = FILE_DISPOSITION_INFO { DeleteFile: 1 };
    // SAFETY: the file is open, and this is as long as it is.
    unsafe {
        SetFileInformationByHandle(
            handle(&file),
            FileDispositionInfo,
            (&raw const doomed).cast(),
            size_of_val(&doomed) as u32,
        )
        .unwrap();
    }
    assert!(is_doomed(&file));
    assert_eq!(what_became(&file, &at, Ok(())).0, Binned::WouldDelete);
    drop(file);
    assert_eq!(fs::read(&path).unwrap(), b"a");
}

/// A folder of the test's that says a provider syncs it, until this is dropped.
struct Synced<'a>(&'a Path);

impl Synced<'_> {
    fn new(folder: &Path) -> Synced<'_> {
        let registration = CF_SYNC_REGISTRATION {
            StructSize: size_of::<CF_SYNC_REGISTRATION>() as u32,
            ProviderName: w!("DiskSpaceTest"),
            ProviderVersion: w!("1"),
            ..Default::default()
        };
        let mut policies = CF_SYNC_POLICIES {
            StructSize: size_of::<CF_SYNC_POLICIES>() as u32,
            ..Default::default()
        };
        policies.Hydration.Primary = CF_HYDRATION_POLICY_FULL;
        policies.Population.Primary = CF_POPULATION_POLICY_ALWAYS_FULL;
        let path = HSTRING::from(folder);
        let flags = CF_REGISTER_FLAG_NONE;
        // SAFETY: everything given lives through the call.
        unsafe { CfRegisterSyncRoot(&path, &registration, &policies, flags) }.unwrap();
        Synced(folder)
    }

    /// A file that is online only.
    fn online(&self, name: &str) -> PathBuf {
        let wide = HSTRING::from(name);
        let id = [1_u8];
        let mut file = [CF_PLACEHOLDER_CREATE_INFO {
            RelativeFileName: PCWSTR(wide.as_ptr()),
            FileIdentity: id.as_ptr().cast(),
            FileIdentityLength: 1,
            Flags: CF_PLACEHOLDER_CREATE_FLAG_MARK_IN_SYNC,
            ..Default::default()
        }];
        file[0].FsMetadata.FileSize = 5;
        let path = HSTRING::from(self.0);
        // SAFETY: everything given lives through the call.
        unsafe { CfCreatePlaceholders(&path, &mut file, CF_CREATE_FLAG_STOP_ON_ERROR, None) }
            .unwrap();
        self.0.join(name)
    }
}

impl Drop for Synced<'_> {
    fn drop(&mut self) {
        // SAFETY: the string lives through the call.
        let _ = unsafe { CfUnregisterSyncRoot(&HSTRING::from(self.0)) };
    }
}

#[test]
fn what_a_provider_syncs_is_told_by_windows() {
    let own = Own::new();
    let (folder, outside) = (own.folder("cloud"), own.folder("outside"));
    let cloud = Verdict::Careful(guard::CLOUD);
    assert_eq!(Windows.verdict(&folder), Verdict::Allowed);
    let synced = Synced::new(&folder);
    assert_eq!(Windows.verdict(&folder), Verdict::Never(A_SYNC_ROOT));
    assert_eq!(try_to_put(&folder), Binned::Refused);
    assert_eq!(Windows.verdict(&folder.join("a.txt")), cloud);
    assert_eq!(Windows.verdict(&folder.join(r"sub\b.txt")), cloud);
    assert_eq!(Windows.verdict(&folder.join("sub")), cloud);
    // The question was put before that.
    let (file, other) = (folder.join("a.txt"), Some("another reason"));
    let seen = Windows.seen(&file).unwrap();
    for told in [None, other] {
        assert_eq!(Windows.recycle(&file, &seen, told), Binned::Warned);
    }
    assert!(is_whole(&folder));
    // A link is where it is, not where it leads.
    let into = own.junction("into", &folder);
    assert_eq!(Windows.verdict(&into), Verdict::Allowed);
    let out = own.junction(r"cloud\out", &outside);
    assert_eq!(Windows.verdict(&out), cloud);

    let online = synced.online("online.bin");
    assert_eq!(Windows.verdict(&online), Verdict::Never(ONLINE));
    assert_eq!(try_to_put(&online), Binned::Refused);
    assert!(online.exists() && is_whole(&folder));
}

#[test]
fn the_shell_s_answers_are_told_apart() {
    assert!(would_delete(COPYENGINE_E_RECYCLE_FORCE_NUKE));
    assert!(would_delete(COPYENGINE_E_RECYCLE_BIN_NOT_FOUND));
    assert!(!would_delete(COPYENGINE_E_ACCESS_DENIED_SRC));
    assert!(!would_delete(COPYENGINE_E_SHARING_VIOLATION_SRC));
    assert!(is_in_use(COPYENGINE_E_SHARING_VIOLATION_SRC));
    assert!(!is_in_use(COPYENGINE_E_RECYCLE_SIZE_TOO_BIG) && !is_in_use(E_CHANGED_STATE));
}

#[test]
fn only_a_place_in_a_bin_is_one() {
    let is = |path: &str, volume: &str| {
        let at = Parts::of(Path::new(path)).unwrap();
        is_binned(&at, Path::new(volume))
    };
    assert!(is(r"C:\$RECYCLE.BIN\S-1-5-21\$R1.txt", r"C:\"));
    assert!(is(r"C:\mount\$Recycle.Bin\S-1-5-21\$R1", r"C:\mount"));
    assert!(!is(r"C:\mount\$Recycle.Bin\S-1-5-21\$R1", r"C:\"));
    assert!(!is(r"C:\$Recycle.Bin\S-1-5-21\mine.txt", r"C:\"));
    assert!(!is(r"C:\a\$R1.txt", r"C:\"));
    assert!(!is(r"C:\a\$Recycle.Bin", r"C:\"));
    // Windows itself is always on a drive with a letter.
    let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
    let root = system.ancestors().last().unwrap().to_owned();
    assert_eq!(volume(&Parts::of(&system).unwrap()), root);
}

#[test]
fn the_drive_of_windows_is_among_the_drives() {
    let root = std::env::var_os("SystemRoot").unwrap();
    let root = Path::new(&root).parent().unwrap();
    let drives = Windows.drives();
    let drive = drives.iter().find(|drive| drive.root == root).unwrap();
    assert!(drive.total > 0 && drive.free <= drive.total);
}
