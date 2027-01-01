//! Loaded by Explorer, and by any program that shows its menu: whatever goes wrong here goes wrong there. So it does little: it
//! shows what `file-menu` wrote into the registry, and hands what was chosen to the running program. It opens no file, starts
//! no program or thread, and a panic ends at its door.

#![cfg(windows)]
// The linker would like the two names below to be left out of a library for linking, which nobody makes.
#![allow(linker_messages)]

use std::cell::{Ref as Reading, RefCell};
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use file_menu::{event, File, Item, Told, What, VALUE};
use windows::core::{
    implement, IUnknown, Interface, Ref, Result, BOOL, GUID, HRESULT, HSTRING, PCWSTR, PSTR, PWSTR,
};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::{RegGetValueW, HKEY, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
use windows::Win32::System::SystemServices::{SFGAO_FOLDER, SFGAO_STREAM};
use windows::Win32::System::Threading::{OpenEventW, SYNCHRONIZATION_SYNCHRONIZE};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// How many objects of this DLL there are.
static ALIVE: AtomicUsize = AtomicUsize::new(0);

struct Alive;

impl Alive {
    fn new() -> Alive {
        ALIVE.fetch_add(1, Ordering::SeqCst);
        Alive
    }
}

impl Drop for Alive {
    fn drop(&mut self) {
        ALIVE.fetch_sub(1, Ordering::SeqCst);
    }
}

/// No panic goes on into Explorer.
fn calm<T>(run: impl FnOnce() -> Result<T>) -> Result<T> {
    catch_unwind(AssertUnwindSafe(run)).unwrap_or_else(|_| Err(E_UNEXPECTED.into()))
}

/// # Safety
/// As COM calls it.
#[no_mangle]
unsafe extern "system" fn DllGetClassObject(
    class: *const GUID,
    kind: *const GUID,
    made: *mut *mut c_void,
) -> HRESULT {
    if class.is_null() || kind.is_null() || made.is_null() {
        return E_POINTER;
    }
    let make = || {
        // SAFETY: they were given by COM and are not null.
        let class = unsafe { *class }.to_u128();
        let maker: IClassFactory = Maker {
            class,
            _alive: Alive::new(),
        }
        .into();
        // SAFETY: as above.
        unsafe { maker.query(kind, made).ok() }
    };
    calm(make).map_or_else(|e| e.code(), |()| S_OK)
}

#[no_mangle]
extern "system" fn DllCanUnloadNow() -> HRESULT {
    match ALIVE.load(Ordering::SeqCst) {
        0 => S_OK,
        _ => S_FALSE,
    }
}

#[implement(IClassFactory)]
struct Maker {
    class: u128,
    _alive: Alive,
}

#[allow(non_snake_case)]
impl IClassFactory_Impl for Maker_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        kind: *const GUID,
        made: *mut *mut c_void,
    ) -> Result<()> {
        if !outer.is_null() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        calm(|| {
            let entry: IUnknown = Entry {
                class: self.class,
                items: Own::default(),
                chosen: Own::default(),
                icon: Own::default(),
                _alive: Alive::new(),
            }
            .into();
            // SAFETY: COM gives a kind and a place for it.
            unsafe { entry.query(kind, made).ok() }
        })
    }

    fn LockServer(&self, lock: BOOL) -> Result<()> {
        match lock.as_bool() {
            true => std::mem::forget(Alive::new()),
            false => drop(Alive),
        }
        Ok(())
    }
}

/// For the one thread an object is of: where the class is registered it says so, and the object does not say otherwise (`Agile`).
#[derive(Default)]
struct Own<T>(RefCell<T>);

// SAFETY: COM lets no other thread come to it.
unsafe impl<T> Send for Own<T> {}
// SAFETY: as above.
unsafe impl<T> Sync for Own<T> {}

impl<T> Own<T> {
    /// Explorer may ask for something else while it is asked.
    fn get(&self) -> Result<Reading<'_, T>> {
        self.0.try_borrow().map_err(|_| E_UNEXPECTED.into())
    }

    fn set(&self, value: T) -> Result<()> {
        *self.0.try_borrow_mut().map_err(|_| E_UNEXPECTED)? = value;
        Ok(())
    }
}

/// One menu.
#[implement(IShellExtInit, IContextMenu, Agile = false)]
struct Entry {
    class: u128,
    items: Own<Option<IShellItemArray>>,
    /// The files, and what each command stands for.
    chosen: Own<(Vec<PathBuf>, Vec<Option<u16>>)>,
    icon: Own<Option<Icon>>,
    _alive: Alive,
}

struct Icon(HBITMAP);

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: it is this one's own, and the menu it was in is gone.
        let _ = unsafe { DeleteObject(self.0.into()) };
    }
}

#[allow(non_snake_case)]
impl IShellExtInit_Impl for Entry_Impl {
    fn Initialize(&self, _: *const ITEMIDLIST, data: Ref<IDataObject>, _: HKEY) -> Result<()> {
        calm(|| {
            // SAFETY: Explorer gives the object.
            let items = unsafe { SHCreateShellItemArrayFromDataObject(data.ok()?) }?;
            self.items.set(Some(items))
        })
    }
}

#[allow(non_snake_case)]
impl IContextMenu_Impl for Entry_Impl {
    fn QueryContextMenu(&self, menu: HMENU, at: u32, first: u32, last: u32, how: u32) -> HRESULT {
        let nothing = HRESULT(0);
        if how & CMF_DEFAULTONLY != 0 {
            return nothing;
        }
        // SAFETY: the menu is Explorer's, and there for the call.
        let shown = calm(|| unsafe { self.show(menu, at, first, last) });
        // So many commands were taken.
        shown.map_or(nothing, |taken| HRESULT(i32::from(taken)))
    }

    fn InvokeCommand(&self, what: *const CMINVOKECOMMANDINFO) -> Result<()> {
        calm(|| {
            // SAFETY: Explorer gives it.
            let what = unsafe { what.as_ref() }.ok_or(E_POINTER)?;
            // A text instead of a number is a command by its name. There is none here.
            let number = what.lpVerb.0 as usize;
            let chosen = self.chosen.get()?;
            let command = chosen.1.get(number).copied().flatten();
            hand_on(self.class, &chosen.0, command.ok_or(E_INVALIDARG)?)
        })
    }

    fn GetCommandString(&self, _: usize, _: u32, _: *const u32, _: PSTR, _: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}

impl Entry {
    /// How many commands were taken.
    ///
    /// # Safety
    /// There is such a menu.
    unsafe fn show(&self, menu: HMENU, at: u32, first: u32, last: u32) -> Result<u16> {
        let items = self.items.get()?;
        let (Some(items), true) = (&*items, is_there(self.class)) else {
            return Ok(0);
        };
        let Some(told) = told(self.class) else {
            return Ok(0);
        };
        let Some((files, paths)) = selected(items, &told) else {
            return Ok(0);
        };
        let shown = told.shown(&files);
        if shown.is_empty() {
            return Ok(0);
        }
        let mut commands = vec![None];
        // SAFETY: as above, and the new ones are of this call until they are put into another.
        unsafe {
            let list = fill(&shown, first, last, &mut commands)?;
            // That of a menu before, if it was asked for twice, may still be shown.
            if self.icon.get()?.is_none() {
                self.icon
                    .set(told.icon.as_deref().and_then(|i| picture(i)))?;
            }
            let icon = self.icon.get()?;
            let title = HSTRING::from(&told.title);
            let mut one = MENUITEMINFOW {
                cbSize: size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_STRING | MIIM_ID | MIIM_SUBMENU,
                wID: first,
                hSubMenu: list,
                dwTypeData: PWSTR(title.as_ptr().cast_mut()),
                ..Default::default()
            };
            if let Some(icon) = &*icon {
                one.fMask |= MIIM_BITMAP;
                one.hbmpItem = icon.0;
            }
            if let Err(e) = InsertMenuItemW(menu, at, true, &one) {
                let _ = DestroyMenu(list);
                return Err(e);
            }
        }
        let taken = commands.len() as u16;
        self.chosen.set((paths, commands))?;
        Ok(taken)
    }
}

/// A list with these in it, and what is below them.
///
/// # Safety
/// Only calls to Windows.
unsafe fn fill(
    items: &[Item],
    first: u32,
    last: u32,
    commands: &mut Vec<Option<u16>>,
) -> Result<HMENU> {
    // SAFETY: the list is of this call.
    unsafe {
        let list = CreatePopupMenu()?;
        let mut add = |item: &Item| -> Result<()> {
            if item.line {
                AppendMenuW(list, MF_SEPARATOR, 0, None)?;
            }
            // The first is that of the entry itself.
            let id = first + commands.len() as u32;
            if id > last || commands.len() >= usize::from(u16::MAX) {
                return Err(E_BOUNDS.into());
            }
            let label = HSTRING::from(&item.label);
            match &item.what {
                What::Do(number) => {
                    commands.push(Some(*number));
                    AppendMenuW(list, MF_STRING, id as usize, &label)
                }
                What::More(items) => {
                    let below = fill(items, first, last, commands)?;
                    let added = AppendMenuW(list, MF_POPUP, below.0 as usize, &label);
                    added.inspect_err(|_| drop(DestroyMenu(below)))
                }
            }
        };
        let filled = items.iter().try_for_each(&mut add);
        filled.inspect_err(|_| drop(DestroyMenu(list)))?;
        Ok(list)
    }
}

/// Whether the program still runs. One that was killed takes nothing away.
fn is_there(class: u128) -> bool {
    let name = HSTRING::from(event(class));
    // SAFETY: the name outlives the call, and what is opened is closed.
    unsafe {
        let open = OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, false, &name);
        open.map(|event| CloseHandle(event)).is_ok()
    }
}

/// What the program wrote.
fn told(class: u128) -> Option<Told> {
    let class = GUID::from_u128(class);
    let key = HSTRING::from(format!(r"Software\Classes\CLSID\{{{class:?}}}"));
    let name = HSTRING::from(VALUE);
    let mut bytes = 0;
    // SAFETY: the names outlive the calls, and no more is written than there is room for.
    unsafe {
        let read = |to: Option<*mut c_void>, bytes: &mut u32| {
            let user = HKEY_CURRENT_USER;
            RegGetValueW(user, &key, &name, RRF_RT_REG_SZ, None, to, Some(bytes))
        };
        read(None, &mut bytes).ok().ok()?;
        let mut text = vec![0_u16; bytes as usize / 2 + 1];
        bytes = text.len() as u32 * 2;
        read(Some(text.as_mut_ptr().cast()), &mut bytes).ok().ok()?;
        let end = text.iter().position(|c| *c == 0)?;
        serde_json::from_str(&String::from_utf16_lossy(&text[..end])).ok()
    }
}

/// All of them, if there may be something for all: what Explorer knows, no file is opened.
fn selected(items: &IShellItemArray, told: &Told) -> Option<(Vec<File>, Vec<PathBuf>)> {
    /// PKEY_Size
    const SIZE: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0xb725f130_47ef_101a_a5f1_02608c9eebac),
        pid: 12,
    };
    let one = |n| {
        // SAFETY: the name is this thread's own, ends with a zero, and is freed once it was read.
        unsafe {
            let item = items.GetItemAt(n).ok()?;
            let is = item.GetAttributes(SFGAO_FOLDER | SFGAO_STREAM).ok()?;
            // An archive is both.
            if is & SFGAO_FOLDER == SFGAO_FOLDER && is & SFGAO_STREAM != SFGAO_STREAM {
                return None;
            }
            let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            use std::os::windows::ffi::OsStringExt;
            let path = PathBuf::from(std::ffi::OsString::from_wide(name.as_wide()));
            CoTaskMemFree(Some(name.0.cast()));
            let extension = path.extension()?.to_string_lossy().to_lowercase();
            told.group(&extension)?;
            let item = item.cast::<IShellItem2>().ok()?;
            let bytes = item.GetUInt64(&SIZE).unwrap_or(0);
            Some((File { extension, bytes }, path))
        }
    };
    // SAFETY: only a call to it.
    let count = unsafe { items.GetCount() }.ok()?;
    (0..count).map(one).collect()
}

/// The first picture in a file, as a menu shows it.
///
/// # Safety
/// Only calls to Windows.
unsafe fn picture(file: &str) -> Option<Icon> {
    let file = HSTRING::from(file);
    // SAFETY: everything made here is freed here, but for what is given back.
    unsafe {
        let (wide, high) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
        let mut icon = HICON::default();
        SHDefExtractIconW(&file, 0, 0, Some(&mut icon), None, wide as u32)
            .ok()
            .ok()?;
        if icon.is_invalid() {
            return None;
        }
        let about = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: wide,
                biHeight: -high,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut dots = std::ptr::null_mut();
        let made = CreateDIBSection(None, &about, DIB_RGB_COLORS, &mut dots, None, 0);
        let made = made.ok().map(Icon);
        if let Some(made) = &made {
            let on = CreateCompatibleDC(None);
            let was = SelectObject(on, made.0.into());
            let _ = DrawIconEx(on, 0, 0, icon, wide, high, 0, None, DI_NORMAL);
            SelectObject(on, was);
            let _ = DeleteDC(on);
        }
        let _ = DestroyIcon(icon);
        made
    }
}

/// To the object of the running program, which hands it on and is back at once.
fn hand_on(class: u128, files: &[PathBuf], number: u16) -> Result<()> {
    let mut lines: Vec<u16> = Vec::new();
    for file in files {
        lines.extend(file.as_os_str().encode_wide());
        lines.push(b'\n'.into());
    }
    lines.push(0);
    // SAFETY: the texts end with a zero and outlive the calls.
    unsafe {
        let one: IExecuteCommand =
            CoCreateInstance(&GUID::from_u128(class), None, CLSCTX_LOCAL_SERVER)?;
        // So that a window it opens comes to the front.
        let _ = CoAllowSetForegroundWindow(&one, None);
        let named: IInitializeCommand = one.cast()?;
        named.Initialize(&HSTRING::from(number.to_string()), None)?;
        one.SetParameters(PCWSTR(lines.as_ptr()))?;
        one.Execute()
    }
}
