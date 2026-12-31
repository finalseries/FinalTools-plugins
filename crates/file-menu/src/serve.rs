//! The object Explorer hands the files to, on a thread that does nothing else.

use std::ffi::c_void;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use windows::core::{implement, IUnknown, Interface, Ref, Result, BOOL, GUID, PCWSTR};
use windows::Win32::Foundation::{E_NOTIMPL, LPARAM, POINT, WPARAM};
use windows::Win32::System::Com::StructuredStorage::IPropertyBag;
use windows::Win32::System::Com::{
    CoInitializeEx, CoRegisterClassObject, CoRevokeClassObject, CoTaskMemFree, CoUninitialize,
    IClassFactory, IClassFactory_Impl, CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED,
    REGCLS_MULTIPLEUSE,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Shell::{
    IExecuteCommand, IExecuteCommand_Impl, IInitializeCommand, IInitializeCommand_Impl,
    IObjectWithSelection, IObjectWithSelection_Impl, IShellItemArray, SHChangeNotify,
    SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, PeekMessageW, PostThreadMessageW, TranslateMessage, MSG,
    PM_NOREMOVE, WM_QUIT,
};

use crate::{keys, Group, Owner};

type Chosen = Box<dyn Fn(Vec<PathBuf>, u16) + Send>;

pub struct Link {
    thread: u32,
    ends: Option<JoinHandle<()>>,
}

impl Drop for Link {
    fn drop(&mut self) {
        // SAFETY: the thread is there until it is waited for below, and has a queue since it said that it is ready.
        let _ = unsafe { PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let Some(ends) = self.ends.take() {
            let _ = ends.join();
        }
    }
}

pub fn start(owner: Owner, groups: Vec<Group>, chosen: Chosen) -> io::Result<Link> {
    let (ready, is_ready) = sync_channel(1);
    let ends = std::thread::spawn(move || {
        // SAFETY: the thread is new and has no apartment yet.
        let begun = unsafe { begin(&owner, &groups, chosen) };
        let class = match begun {
            Ok(class) => class,
            Err(e) => {
                let _ = ready.send(Err(e));
                return;
            }
        };
        // SAFETY: as above.
        unsafe {
            let _ = ready.send(Ok(GetCurrentThreadId()));
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            keys::take_away(&owner, &groups);
            changed();
            let _ = CoRevokeClassObject(class);
            CoUninitialize();
        }
    });
    let thread = is_ready
        .recv()
        .unwrap_or_else(|_| Err(io::ErrorKind::Other.into()))?;
    Ok(Link {
        thread,
        ends: Some(ends),
    })
}

/// The object is there before the entries are.
///
/// # Safety
/// Once for a thread.
unsafe fn begin(owner: &Owner, groups: &[Group], chosen: Chosen) -> io::Result<u32> {
    // SAFETY: all of it is of this thread.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        // From here on it has a queue.
        let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
        let maker: IClassFactory = Maker(Arc::new(Mutex::new(chosen))).into();
        let made = CoRegisterClassObject(
            &GUID::from_u128(owner.class),
            &maker,
            CLSCTX_LOCAL_SERVER,
            REGCLS_MULTIPLEUSE,
        );
        let class = match made {
            Ok(class) => class,
            Err(e) => {
                CoUninitialize();
                return Err(e.into());
            }
        };
        if let Err(e) = keys::put(owner, groups) {
            keys::take_away(owner, groups);
            let _ = CoRevokeClassObject(class);
            CoUninitialize();
            return Err(e);
        }
        changed();
        Ok(class)
    }
}

/// Explorer reads it anew.
fn changed() {
    // SAFETY: nothing is given with it.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

#[implement(IClassFactory)]
struct Maker(Arc<Mutex<Chosen>>);

#[allow(non_snake_case)]
impl IClassFactory_Impl for Maker_Impl {
    fn CreateInstance(
        &self,
        _: Ref<IUnknown>,
        kind: *const GUID,
        made: *mut *mut c_void,
    ) -> Result<()> {
        let one: IUnknown = Choice {
            chosen: self.0.clone(),
            number: Mutex::new(None),
            files: Mutex::new(Vec::new()),
        }
        .into();
        // SAFETY: COM gives a kind and a place for it.
        unsafe { one.query(kind, made).ok() }
    }

    fn LockServer(&self, _: BOOL) -> Result<()> {
        Ok(())
    }
}

/// One choice: Explorer says which it is, then which files, then that it is to be done.
#[implement(IExecuteCommand, IObjectWithSelection, IInitializeCommand)]
struct Choice {
    chosen: Arc<Mutex<Chosen>>,
    number: Mutex<Option<u16>>,
    files: Mutex<Vec<PathBuf>>,
}

fn set<T>(place: &Mutex<T>, value: T) {
    *place.lock().unwrap_or_else(PoisonError::into_inner) = value;
}

#[allow(non_snake_case)]
impl IInitializeCommand_Impl for Choice_Impl {
    fn Initialize(&self, name: &PCWSTR, _: Ref<IPropertyBag>) -> Result<()> {
        // SAFETY: COM gives a name that ends with a zero.
        let name = unsafe { name.to_string() }.unwrap_or_default();
        let number = name.rsplit('-').next().and_then(|n| n.parse().ok());
        set(&self.number, number);
        Ok(())
    }
}

#[allow(non_snake_case)]
impl IObjectWithSelection_Impl for Choice_Impl {
    fn SetSelection(&self, items: Ref<IShellItemArray>) -> Result<()> {
        use std::os::windows::ffi::OsStringExt;
        let items = items.ok()?;
        // SAFETY: each name is this thread's own, ends with a zero, and is freed once it was read.
        let files = unsafe {
            let one = |n| -> Result<PathBuf> {
                let name = items.GetItemAt(n)?.GetDisplayName(SIGDN_FILESYSPATH)?;
                let path = std::ffi::OsString::from_wide(name.as_wide());
                CoTaskMemFree(Some(name.0.cast()));
                Ok(path.into())
            };
            // What is no file on a disk has no such name, and is left out.
            (0..items.GetCount()?).filter_map(|n| one(n).ok()).collect()
        };
        set(&self.files, files);
        Ok(())
    }

    fn GetSelection(&self, _: *const GUID, _: *mut *mut c_void) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}

#[allow(non_snake_case)]
impl IExecuteCommand_Impl for Choice_Impl {
    fn SetKeyState(&self, _: u32) -> Result<()> {
        Ok(())
    }

    fn SetParameters(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn SetPosition(&self, _: &POINT) -> Result<()> {
        Ok(())
    }

    fn SetShowWindow(&self, _: i32) -> Result<()> {
        Ok(())
    }

    fn SetNoShowUI(&self, _: BOOL) -> Result<()> {
        Ok(())
    }

    fn SetDirectory(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn Execute(&self) -> Result<()> {
        let take = |files: &Mutex<Vec<PathBuf>>| {
            std::mem::take(&mut *files.lock().unwrap_or_else(PoisonError::into_inner))
        };
        let files = take(&self.files);
        let number = *self.number.lock().unwrap_or_else(PoisonError::into_inner);
        if let (Some(number), false) = (number, files.is_empty()) {
            let chosen = self.chosen.lock().unwrap_or_else(PoisonError::into_inner);
            chosen(files, number);
        }
        Ok(())
    }
}
