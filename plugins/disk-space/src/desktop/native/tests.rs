//! Only on what the tests make themselves, in a folder of their own. What goes to the person's recycle bin is tiny, and
//! taken out of it again by the place it says it has.

use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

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
    let (how, bin) = on_a_thread(|| put_in_bin(path)).unwrap();
    (how, bin.map(|at| at.path()))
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
    assert_eq!(Windows.recycle(&folder), Binned::Gone);
}

#[test]
fn only_the_link_goes_and_not_what_it_leads_to() {
    let own = Own::new();
    let target = own.folder("target");
    let link = own.junction("link", &target);
    // Behind the link it is another place than the one asked about.
    assert_eq!(Windows.recycle(&link.join("a.txt")), Binned::Changed);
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
    assert_eq!(Windows.recycle(&folder), Binned::Refused);
    assert_eq!(Windows.recycle(&folder.join(r"sub\b.txt")), Binned::Refused);
    drop(used);
    assert!(is_whole(&folder));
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
    assert_eq!(Windows.recycle(&large), Binned::WouldDelete);
    assert_eq!(fs::metadata(&large).unwrap().len(), 15 << 40);
    assert_eq!(Windows.recycle(&folder), Binned::WouldDelete);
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
    assert_eq!(Windows.recycle(&deep), Binned::WouldDelete);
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
    assert_eq!(Windows.recycle(&dotted), Binned::Refused);
    assert!(fs::exists(&long).unwrap() && own.0.join("box").exists());
}

/// Read only.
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
    assert_eq!(
        Windows.verdict(&std::env::temp_dir().join("disk-space-none")),
        Verdict::Never(UNSURE)
    );
}

#[test]
fn a_thing_that_was_replaced_is_noticed() {
    let own = Own::new();
    let folder = own.folder("one");
    let at = Parts::of(&folder).unwrap();
    let file = open(&at, FILE_READ_ATTRIBUTES.0, 0).unwrap();
    assert!(is_still(&file, &at));
    fs::rename(&folder, own.0.join("moved")).unwrap();
    assert!(!is_still(&file, &at));
    own.folder("one");
    assert!(!is_still(&file, &at));
    let sent = on_a_thread(|| send(&file, &at)).unwrap();
    assert_eq!(sent.unwrap_err().code(), E_CHANGED_STATE);
    assert!(is_whole(&folder));
}

#[test]
fn a_deletion_on_the_way_is_taken_back() {
    let own = Own::new();
    let path = own.folder("kept").join("a.txt");
    let at = Parts::of(&path).unwrap();
    let file = open(&at, FILE_READ_ATTRIBUTES.0 | DELETE.0, 0).unwrap();
    assert_eq!(take_back(&file), None);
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
    assert_eq!(take_back(&file), Some(true));
    drop(file);
    assert!(path.exists());
}

#[test]
fn the_shell_s_answers_are_told_apart() {
    use windows::Win32::UI::Shell::{
        COPYENGINE_E_ACCESS_DENIED_SRC, COPYENGINE_E_SHARING_VIOLATION_SRC,
    };
    assert!(would_delete(COPYENGINE_E_RECYCLE_FORCE_NUKE));
    assert!(would_delete(COPYENGINE_E_RECYCLE_BIN_NOT_FOUND));
    assert!(!would_delete(COPYENGINE_E_ACCESS_DENIED_SRC));
    assert!(!would_delete(COPYENGINE_E_SHARING_VIOLATION_SRC));
}

#[test]
fn only_a_place_in_a_bin_is_one() {
    let is = |path: &str| is_binned(&Parts::of(Path::new(path)).unwrap());
    assert!(is(r"C:\$RECYCLE.BIN\S-1-5-21\$R1.txt"));
    assert!(is(r"C:\mount\$Recycle.Bin\S-1-5-21\$R1"));
    assert!(!is(r"C:\a\$R1.txt"));
    assert!(!is(r"C:\a\$Recycle.Bin"));
}

#[test]
fn the_drive_of_windows_is_among_the_drives() {
    let root = std::env::var_os("SystemRoot").unwrap();
    let root = Path::new(&root).parent().unwrap();
    let drives = Windows.drives();
    let drive = drives.iter().find(|drive| drive.root == root).unwrap();
    assert!(drive.total > 0 && drive.free <= drive.total);
}
