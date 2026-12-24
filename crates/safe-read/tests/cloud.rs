//! Files that are online only, as a program that keeps them there makes them: this test is that program, and knows of every
//! byte it is asked for.
#![cfg(windows)]

mod common;

use std::collections::HashMap;
use std::ffi::c_void;
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use common::*;
use safe_read::{Action, Reason, State, Why};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{NTSTATUS, STATUS_CLOUD_FILE_NETWORK_UNAVAILABLE, STATUS_SUCCESS};
use windows::Win32::Storage::CloudFilters::*;
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_NORMAL, FILE_BASIC_INFO};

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
}

impl Online {
    fn new(files: &[(&str, Way)]) -> windows::core::Result<Online> {
        let folder = Folder::new("cloud");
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
        policies.Population.Primary = CF_POPULATION_POLICY_ALWAYS_FULL;
        let table = [
            CF_CALLBACK_REGISTRATION {
                Type: CF_CALLBACK_TYPE_FETCH_DATA,
                Callback: Some(fetch),
            },
            CF_CALLBACK_REGISTRATION {
                Type: CF_CALLBACK_TYPE_NONE,
                Callback: None,
            },
        ];
        // SAFETY: every string and structure outlives its call; the cloud outlives the connection (`drop`).
        let key = unsafe {
            CfRegisterSyncRoot(&root, &registration, &policies, CF_REGISTER_FLAG_NONE)?;
            CfConnectSyncRoot(
                &root,
                table.as_ptr(),
                Some(Arc::as_ptr(&cloud).cast::<c_void>()),
                CF_CONNECT_FLAG_NONE,
            )
            .inspect_err(|_| {
                let _ = CfUnregisterSyncRoot(&root);
            })?
        };
        // From here on it is disconnected whatever fails.
        let online = Online { folder, cloud, key };
        for (name, _) in files {
            online.place(name)?;
        }
        Ok(online)
    }

    /// Puts a file there that is online.
    fn place(&self, name: &str) -> windows::core::Result<()> {
        let root = HSTRING::from(self.folder.0.as_path());
        let wide = HSTRING::from(name);
        let mut file = CF_PLACEHOLDER_CREATE_INFO {
            RelativeFileName: PCWSTR(wide.as_ptr()),
            FileIdentity: name.as_ptr().cast(),
            FileIdentityLength: name.len() as u32,
            Flags: CF_PLACEHOLDER_CREATE_FLAG_MARK_IN_SYNC,
            ..CF_PLACEHOLDER_CREATE_INFO::default()
        };
        file.FsMetadata.FileSize = SIZE as i64;
        file.FsMetadata.BasicInfo = FILE_BASIC_INFO {
            CreationTime: 133_000_000_000_000_000,
            LastAccessTime: 133_000_000_000_000_000,
            LastWriteTime: 133_000_000_000_000_000,
            ChangeTime: 133_000_000_000_000_000,
            FileAttributes: FILE_ATTRIBUTE_NORMAL.0,
        };
        // SAFETY: as above.
        unsafe { CfCreatePlaceholders(&root, &mut [file], CF_CREATE_FLAG_NONE, None)? };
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

/// Brings the first part of a file, as another program that reads it would.
fn read_some(path: &Path) {
    let mut some = vec![0; 1_000];
    std::io::Read::read_exact(&mut std::fs::File::open(path).unwrap(), &mut some).unwrap();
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
        let State::Card(card) = &view.state else {
            panic!()
        };
        assert_eq!(card.size, Some(SIZE as u64));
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
