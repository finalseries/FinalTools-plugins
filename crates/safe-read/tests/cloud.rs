//! Files that are online only, as a program that keeps them there makes them: this test is that program, and knows of every
//! byte it is asked for.
#![cfg(windows)]

mod common;

use std::collections::HashMap;
use std::ffi::c_void;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use common::*;
use safe_read::facts::{About, Count, Counting, Fact, Tree};
use safe_read::{Action, Reason, State, Why};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{
    HANDLE, NTSTATUS, STATUS_CLOUD_FILE_NETWORK_UNAVAILABLE, STATUS_SUCCESS,
};
use windows::Win32::Storage::CloudFilters::*;
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, FILE_BASIC_INFO, FILE_FLAGS_AND_ATTRIBUTES,
    FILE_READ_ATTRIBUTES,
};

const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
const SIZE: usize = 300_000;

/// What becomes of a file that is asked for.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    Comes,
    /// The computer is offline, or the person said no.
    Fails,
    /// Until the test says so.
    Waits,
}

#[derive(Default)]
struct Cloud {
    ways: HashMap<String, Way>,
    /// Bytes asked for, by file.
    asked: Mutex<HashMap<String, u64>>,
    /// How often a list was asked for.
    lists: Mutex<u32>,
    go: Mutex<bool>,
    went: Condvar,
}

unsafe extern "system" fn fetch(
    info: *const CF_CALLBACK_INFO,
    parameters: *const CF_CALLBACK_PARAMETERS,
) {
    // SAFETY: as Windows calls it: both are valid during the call, and the context is the `Cloud` that outlives the
    // connection.
    unsafe {
        let (info, wanted) = (&*info, (*parameters).Anonymous.FetchData);
        let cloud = &*info.CallbackContext.cast::<Cloud>();
        let identity = std::slice::from_raw_parts(
            info.FileIdentity.cast::<u8>(),
            info.FileIdentityLength as usize,
        );
        let name = String::from_utf8_lossy(identity).into_owned();
        let way = cloud.ways[&name];
        let (offset, length) = (wanted.RequiredFileOffset, wanted.RequiredLength);
        *cloud.asked.lock().unwrap().entry(name).or_default() += length as u64;
        if way == Way::Waits {
            let go = cloud.go.lock().unwrap();
            drop(cloud.went.wait_while(go, |go| !*go).unwrap());
        }
        let bytes = png(SIZE, 7);
        let status = match way {
            Way::Fails => STATUS_CLOUD_FILE_NETWORK_UNAVAILABLE,
            _ => STATUS_SUCCESS,
        };
        give(info, status, &bytes, offset, length);
    }
}

/// Somebody wants to know what is in a folder whose list is online. There is nothing in it.
unsafe extern "system" fn list(info: *const CF_CALLBACK_INFO, _: *const CF_CALLBACK_PARAMETERS) {
    // SAFETY: as in `fetch`.
    unsafe {
        let info = &*info;
        let cloud = &*info.CallbackContext.cast::<Cloud>();
        *cloud.lists.lock().unwrap() += 1;
        let operation = CF_OPERATION_INFO {
            StructSize: size_of::<CF_OPERATION_INFO>() as u32,
            Type: CF_OPERATION_TYPE_TRANSFER_PLACEHOLDERS,
            ConnectionKey: info.ConnectionKey,
            TransferKey: info.TransferKey,
            ..CF_OPERATION_INFO::default()
        };
        let mut parameters = CF_OPERATION_PARAMETERS {
            ParamSize: size_of::<CF_OPERATION_PARAMETERS>() as u32,
            ..CF_OPERATION_PARAMETERS::default()
        };
        parameters.Anonymous.TransferPlaceholders.CompletionStatus = STATUS_SUCCESS;
        // That is all of it: nobody is to ask again.
        parameters.Anonymous.TransferPlaceholders.Flags =
            CF_OPERATION_TRANSFER_PLACEHOLDERS_FLAG_DISABLE_ON_DEMAND_POPULATION;
        let _ = CfExecute(&operation, &mut parameters);
    }
}

unsafe fn give(info: &CF_CALLBACK_INFO, status: NTSTATUS, bytes: &[u8], offset: i64, length: i64) {
    let operation = CF_OPERATION_INFO {
        StructSize: size_of::<CF_OPERATION_INFO>() as u32,
        Type: CF_OPERATION_TYPE_TRANSFER_DATA,
        ConnectionKey: info.ConnectionKey,
        TransferKey: info.TransferKey,
        ..CF_OPERATION_INFO::default()
    };
    let mut parameters = CF_OPERATION_PARAMETERS {
        ParamSize: size_of::<CF_OPERATION_PARAMETERS>() as u32,
        ..CF_OPERATION_PARAMETERS::default()
    };
    parameters.Anonymous.TransferData.CompletionStatus = status;
    parameters.Anonymous.TransferData.Buffer = bytes.as_ptr().wrapping_add(offset as usize).cast();
    parameters.Anonymous.TransferData.Offset = offset;
    parameters.Anonymous.TransferData.Length = length;
    // SAFETY: the buffer holds that much from there on, and both structures say what they are.
    // Refused when the request was taken back meanwhile.
    let _ = unsafe { CfExecute(&operation, &mut parameters) };
}

/// A folder whose files are online.
struct Online {
    folder: Folder,
    cloud: Arc<Cloud>,
    key: CF_CONNECTION_KEY,
    /// There is one at a time: with two at once a computer that had none before once did not find what it needed.
    _alone: MutexGuard<'static, ()>,
}

impl Online {
    fn new(files: &[(&str, Way)]) -> windows::core::Result<Online> {
        Online::with(files, CF_POPULATION_POLICY_ALWAYS_FULL)
    }

    fn with(
        files: &[(&str, Way)],
        lists: CF_POPULATION_POLICY_PRIMARY,
    ) -> windows::core::Result<Online> {
        static ALONE: Mutex<()> = Mutex::new(());
        // Nothing is wrong with it after a test that failed.
        let alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
        let at = |step: &'static str| move |e: &windows::core::Error| println!("{step}: {e}");
        let folder = Folder::new("cloud");
        for parent in files
            .iter()
            .filter_map(|(name, _)| Path::new(name).parent())
        {
            std::fs::create_dir_all(folder.0.join(parent)).unwrap();
        }
        let ways = files.iter().map(|(n, w)| (n.to_string(), *w)).collect();
        let cloud = Arc::new(Cloud {
            ways,
            ..Cloud::default()
        });
        let root = HSTRING::from(folder.0.as_path());
        let (name, version) = (HSTRING::from("safe-read test"), HSTRING::from("1"));
        let registration = CF_SYNC_REGISTRATION {
            StructSize: size_of::<CF_SYNC_REGISTRATION>() as u32,
            ProviderName: PCWSTR(name.as_ptr()),
            ProviderVersion: PCWSTR(version.as_ptr()),
            ..CF_SYNC_REGISTRATION::default()
        };
        let mut policies = CF_SYNC_POLICIES {
            StructSize: size_of::<CF_SYNC_POLICIES>() as u32,
            ..CF_SYNC_POLICIES::default()
        };
        // Only what is asked for comes, so that a file can be here in part.
        policies.Hydration.Primary = CF_HYDRATION_POLICY_PARTIAL;
        policies.Population.Primary = lists;
        let table = [
            CF_CALLBACK_REGISTRATION {
                Type: CF_CALLBACK_TYPE_FETCH_DATA,
                Callback: Some(fetch),
            },
            CF_CALLBACK_REGISTRATION {
                Type: CF_CALLBACK_TYPE_FETCH_PLACEHOLDERS,
                Callback: Some(list),
            },
            CF_CALLBACK_REGISTRATION {
                Type: CF_CALLBACK_TYPE_NONE,
                Callback: None,
            },
        ];
        // SAFETY: every string and structure outlives its call; the cloud outlives the connection (`drop`).
        let key = unsafe {
            CfRegisterSyncRoot(&root, &registration, &policies, CF_REGISTER_FLAG_NONE)
                .inspect_err(at("registered"))?;
            CfConnectSyncRoot(
                &root,
                table.as_ptr(),
                Some(Arc::as_ptr(&cloud).cast::<c_void>()),
                CF_CONNECT_FLAG_NONE,
            )
            .inspect_err(at("connected"))
            .inspect_err(|_| {
                let _ = CfUnregisterSyncRoot(&root);
            })?
        };
        // From here on it is disconnected whatever fails.
        let online = Online {
            folder,
            cloud,
            key,
            _alone: alone,
        };
        for (name, _) in files {
            online.place(name).inspect_err(at("placed"))?;
        }
        Ok(online)
    }

    /// Puts a file there that is online.
    fn place(&self, name: &str) -> windows::core::Result<()> {
        self.put(name, FILE_ATTRIBUTE_NORMAL, SIZE)
    }

    /// Or a folder of which only that is known.
    fn put(
        &self,
        name: &str,
        attributes: FILE_FLAGS_AND_ATTRIBUTES,
        size: usize,
    ) -> windows::core::Result<()> {
        // The name alone, and where it is by itself: not every Windows takes a path for a name.
        let path = self.folder.path(name);
        let parent = HSTRING::from(path.parent().unwrap());
        let wide = HSTRING::from(path.file_name().unwrap());
        let mut file = CF_PLACEHOLDER_CREATE_INFO {
            RelativeFileName: PCWSTR(wide.as_ptr()),
            FileIdentity: name.as_ptr().cast(),
            FileIdentityLength: name.len() as u32,
            Flags: CF_PLACEHOLDER_CREATE_FLAG_MARK_IN_SYNC,
            ..CF_PLACEHOLDER_CREATE_INFO::default()
        };
        file.FsMetadata.FileSize = size as i64;
        file.FsMetadata.BasicInfo = FILE_BASIC_INFO {
            CreationTime: 133_000_000_000_000_000,
            LastAccessTime: 133_000_000_000_000_000,
            LastWriteTime: 133_000_000_000_000_000,
            ChangeTime: 133_000_000_000_000_000,
            FileAttributes: attributes.0,
        };
        // SAFETY: as above.
        unsafe { CfCreatePlaceholders(&parent, &mut [file], CF_CREATE_FLAG_NONE, None)? };
        Ok(())
    }

    fn asked(&self, name: &str) -> u64 {
        let asked = self.cloud.asked.lock().unwrap();
        asked.get(name).copied().unwrap_or(0)
    }

    fn is_online(&self, name: &str) -> bool {
        let about = std::fs::metadata(self.folder.path(name)).unwrap();
        about.file_attributes() & RECALL_ON_DATA_ACCESS != 0
    }

    fn go(&self) {
        *self.cloud.go.lock().unwrap() = true;
        self.cloud.went.notify_all();
    }
}

impl Drop for Online {
    fn drop(&mut self) {
        self.go();
        // SAFETY: connected and registered once.
        unsafe {
            let _ = CfDisconnectSyncRoot(self.key);
            let _ = CfUnregisterSyncRoot(&HSTRING::from(self.folder.0.as_path()));
        }
    }
}

/// Opening for data access can fetch the whole file. Request only the first page.
fn read_some(path: &Path) {
    let file = std::fs::File::options()
        .access_mode(FILE_READ_ATTRIBUTES.0)
        .open(path)
        .unwrap();
    // SAFETY: the file stays open for the synchronous call.
    unsafe {
        CfHydratePlaceholder(
            HANDLE(file.as_raw_handle()),
            0,
            4096,
            CF_HYDRATE_FLAG_NONE,
            None,
        )
        .unwrap();
    }
}

#[test]
fn a_file_that_is_online_comes_when_the_person_asks_and_not_before() {
    use Way::*;
    let names = [
        ("a.png", Comes),
        ("part.png", Comes),
        ("b.unknown", Comes),
        ("none", Comes),
        ("c.txt", Comes),
        ("fails.png", Fails),
        ("waits.png", Waits),
    ];
    let online = match Online::new(&names) {
        Ok(online) => online,
        Err(e) => return cannot(&format!("no files can be kept online here: {e}")),
    };
    let path = |name: &str| online.folder.path(name);
    let preview = Preview::new();

    read_some(&path("part.png"));
    let part = online.asked("part.png");
    assert!(part > 0 && part < SIZE as u64, "{part}");
    for (name, _) in names {
        let view = preview.show(path(name));
        assert_eq!(why(&view), Why::Online, "{name}");
        assert_eq!(view.action(), Some((Action::Fetch, "下载并预览")));
        assert_eq!(card(&view).size, Fact::Is(SIZE as u64));
        assert!(preview.during(Duration::from_millis(500)).is_empty());
        // Looked at again it is still there.
        assert_eq!(why(&preview.reload()), Why::Online);
        assert!(online.is_online(name), "{name}");
        let asked = if name == "part.png" { part } else { 0 };
        assert_eq!(online.asked(name), asked, "{name}");
    }

    // Another one took the place of the one the person saw: that one they did not agree to.
    preview.show(path("a.png"));
    std::fs::remove_file(path("a.png")).unwrap();
    online.place("a.png").unwrap();
    preview.fetch();
    assert_eq!(why(&preview.until(SOON, settled)), Why::Online);
    assert_eq!(online.asked("a.png"), 0);

    for name in ["a.png", "part.png"] {
        preview.show(path(name));
        preview.fetch();
        preview.until(SOON, |v| v.state == State::Fetching);
        let view = preview.until(SOON, settled);
        println!(
            "{name}: {:?}, {} bytes asked for",
            brief(&view),
            online.asked(name)
        );
        assert!(content(&view) == png(SIZE, 7));
        assert!(!online.is_online(name));
        // It is here now, and a file like any other.
        let asked = online.asked(name);
        assert!(content(&preview.reload()) == png(SIZE, 7));
        assert_eq!(online.asked(name), asked);
    }

    preview.show(path("fails.png"));
    preview.fetch();
    let view = preview.until(SOON, settled);
    assert_eq!(failed(&view), Reason::DownloadFailed);
    assert_eq!(view.action(), Some((Action::Fetch, "重试")));
    assert!(online.is_online("fails.png"));

    // Longer than anything else may take, and left for another file.
    preview.show(path("waits.png"));
    preview.fetch();
    preview.until(SOON, |v| v.state == State::Fetching);
    let quiet = preview.during(Duration::from_secs(11));
    assert!(quiet.is_empty(), "{quiet:?}");
    // The download waits until it is let go on below. How soon another file shows is measured with the processes.
    let began = Instant::now();
    let view = preview.show(path("a.png"));
    let took = began.elapsed();
    println!("left for another file, which showed after {took:?}");
    assert!(took < Duration::from_secs(3), "{took:?}");
    assert!(content(&view) == png(SIZE, 7));
    online.go();
    assert!(preview.during(Duration::from_secs(1)).is_empty());
}

#[test]
fn a_folder_with_files_that_are_online_is_counted_and_nothing_comes() {
    let names = [r"box\a.png", r"box\b.txt"];
    let files = names.map(|name| (name, Way::Comes));
    // Files alone, and with a folder whose list is online as well.
    for lists in [
        CF_POPULATION_POLICY_ALWAYS_FULL,
        CF_POPULATION_POLICY_PARTIAL,
    ] {
        let online = match Online::with(&files, lists) {
            Ok(online) => online,
            Err(e) => return cannot(&format!("no files can be kept online here: {e}")),
        };
        let unlisted = lists == CF_POPULATION_POLICY_PARTIAL;
        if unlisted {
            let name = r"box\unlisted";
            online.put(name, FILE_ATTRIBUTE_DIRECTORY, 0).unwrap();
        }
        online.folder.file(r"box\here", "12345");
        // File Explorer has listed the folder in which somebody chooses. Of its own process Windows asks nothing.
        let mut other = std::process::Command::new("cmd");
        // As it is without what whoever sits here has set for it.
        other.env_remove("DIRCMD").args(["/d", "/c", "dir"]);
        let done = other.arg(&online.folder.0).output();
        assert!(done.unwrap().status.success());
        let before = *online.cloud.lists.lock().unwrap();
        assert_eq!(before, u32::from(unlisted));
        let preview = Preview::new();
        let view = preview.show(online.folder.path("box"));
        let count = Count {
            files: 3,
            folders: u64::from(unlisted),
            bytes: 2 * SIZE as u64 + 5,
            online: 2,
            unlisted: u64::from(unlisted),
            ..Count::default()
        };
        let about = About::Folder(Tree::Counted(count, Counting::Whole));
        assert_eq!(card(&view).about, about);
        assert_eq!(count.misses(), unlisted);
        if unlisted {
            // Chosen itself it is not listed either.
            let view = preview.show(online.folder.path(r"box\unlisted"));
            assert_eq!(card(&view).about, About::Folder(Tree::Online));
        }
        for name in names {
            assert!(online.is_online(name));
            assert_eq!(online.asked(name), 0);
        }
        assert_eq!(*online.cloud.lists.lock().unwrap(), before);
    }
}

#[test]
fn what_is_beside_a_file_is_not_fetched_for_it() {
    let names = [(r"a.png", Way::Comes), (r"box\b.png", Way::Comes)];
    let online = match Online::with(&names, CF_POPULATION_POLICY_PARTIAL) {
        Ok(online) => online,
        Err(e) => return cannot(&format!("no files can be kept online here: {e}")),
    };
    let unlisted = r"box\unlisted";
    online.put(unlisted, FILE_ATTRIBUTE_DIRECTORY, 0).unwrap();
    online.folder.file(r"box\here.png", "here");
    let path = online.folder.file("a.txt", "text");
    // File Explorer has listed them. Of its own process Windows asks nothing, so the worker looks.
    for folder in [online.folder.0.clone(), online.folder.path("box")] {
        let mut other = std::process::Command::new("cmd");
        other.env_remove("DIRCMD").args(["/d", "/c", "dir"]);
        assert!(other.arg(folder).output().unwrap().status.success());
    }
    let lists = *online.cloud.lists.lock().unwrap();
    let lines = "a.png\nbox/b.png\nbox/unlisted/c.png\nbox/here.png\n";
    let naming = online.folder.file("a.names", lines);
    let preview = Preview::new();
    let shown = |path: &Path| String::from_utf8(content(&preview.show(path))).unwrap();
    let here = b"here".iter().map(|b| u64::from(*b)).sum::<u64>();
    assert_eq!(
        shown(&naming),
        format!(
            "a.png: Err(Online)\nbox/b.png: Err(Online)\nbox/unlisted/c.png: Err(Online)\n\
             box/here.png: png 4 {here}\n"
        )
    );
    for (name, _) in names {
        assert!(online.is_online(name));
        assert_eq!(online.asked(name), 0);
    }
    assert_eq!(*online.cloud.lists.lock().unwrap(), lists);

    // Once the person has it here, it is a file like any other, though it still has a reparse point.
    drop(preview);
    assert_eq!(shown_after_fetch(&online, &naming), SIZE);
    let chosen = safe_read::survey::survey(path.as_os_str(), false).unwrap();
    assert!(
        safe_read::beside::find(&chosen, &["a.png"])
            .unwrap()
            .reparse
    );
}

/// How long `a.png` is to the one that names it, after it was brought here.
fn shown_after_fetch(online: &Online, naming: &Path) -> usize {
    let preview = Preview::new();
    preview.show(online.folder.path("a.png"));
    preview.fetch();
    preview.until(
        Duration::from_secs(15),
        |v| matches!(v.state, safe_read::State::Content(ref c) if !c.coming),
    );
    let shown = String::from_utf8(content(&preview.show(naming))).unwrap();
    let line = shown.lines().next().unwrap();
    line.split(' ').nth(2).unwrap().parse().unwrap()
}
