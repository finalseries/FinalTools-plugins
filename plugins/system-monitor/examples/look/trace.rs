//! Which control codes this process sends to devices, and which rights to other processes it asks for: its own calls and
//! those of Windows' libraries in it.
//!
//! Every module's import of `NtDeviceIoControlFile` is pointed at [`hooked`], and that of `NtOpenProcess` at [`opened`],
//! which count and pass on. What another
//! process sends for this one is not seen here: that takes DTrace, as an administrator (03, automatic check 3).

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use windows::core::{s, w};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};

type Ioctl = unsafe extern "system" fn(
    isize,
    isize,
    *const c_void,
    *const c_void,
    *mut c_void,
    u32,
    *const c_void,
    u32,
    *mut c_void,
    u32,
) -> i32;

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcess() -> isize;
    fn K32EnumProcessModules(process: isize, out: *mut HMODULE, bytes: u32, need: *mut u32) -> i32;
    fn VirtualProtect(at: *const c_void, size: usize, new: u32, old: *mut u32) -> i32;
}

type Open = unsafe extern "system" fn(*mut isize, u32, *const c_void, *const c_void) -> i32;

static REAL: AtomicUsize = AtomicUsize::new(0);
static REAL_OPEN: AtomicUsize = AtomicUsize::new(0);
/// By the rights asked for: how often, and how often they were refused.
static RIGHTS: Mutex<BTreeMap<u32, (u32, u32)>> = Mutex::new(BTreeMap::new());
/// By code and, for a property query, the property's number.
static SEEN: Mutex<BTreeMap<(u32, u32), u32>> = Mutex::new(BTreeMap::new());

const QUERY_PROPERTY: u32 = 0x002D_1400;
pub const NO_PROPERTY: u32 = u32::MAX;

unsafe extern "system" fn hooked(
    file: isize,
    event: isize,
    apc: *const c_void,
    context: *const c_void,
    status: *mut c_void,
    code: u32,
    input: *const c_void,
    input_len: u32,
    output: *mut c_void,
    output_len: u32,
) -> i32 {
    let property = if code == QUERY_PROPERTY && input_len >= 4 && !input.is_null() {
        // SAFETY: the caller gives at least four readable bytes there.
        unsafe { input.cast::<u32>().read_unaligned() }
    } else {
        NO_PROPERTY
    };
    if let Ok(mut seen) = SEEN.lock() {
        *seen.entry((code, property)).or_default() += 1;
    }
    // SAFETY: `REAL` is the function this one stands for, set before any import pointed here; the arguments are as given.
    unsafe {
        let real: Ioctl = std::mem::transmute(REAL.load(Ordering::Acquire));
        real(
            file, event, apc, context, status, code, input, input_len, output, output_len,
        )
    }
}

unsafe extern "system" fn opened(
    out: *mut isize,
    rights: u32,
    object: *const c_void,
    who: *const c_void,
) -> i32 {
    // SAFETY: as in `hooked`.
    let status = unsafe {
        let real: Open = std::mem::transmute(REAL_OPEN.load(Ordering::Acquire));
        real(out, rights, object, who)
    };
    if let Ok(mut all) = RIGHTS.lock() {
        let of = all.entry(rights).or_default();
        of.0 += 1;
        of.1 += u32::from(status != 0);
    }
    status
}

/// The rights to processes that were asked for since the last call: how often, and how often in vain.
pub fn rights() -> BTreeMap<u32, (u32, u32)> {
    std::mem::take(&mut *RIGHTS.lock().unwrap())
}

/// Points the imports of every module there is now at [`hooked`] and [`opened`].
fn patch() {
    let real = REAL.load(Ordering::Acquire);
    let real_open = REAL_OPEN.load(Ordering::Acquire);
    let mut modules = vec![HMODULE::default(); 1024];
    let mut need = 0;
    let bytes = size_of_val(&modules[..]) as u32;
    // SAFETY: the list is `bytes` long.
    if unsafe { K32EnumProcessModules(GetCurrentProcess(), modules.as_mut_ptr(), bytes, &mut need) }
        == 0
    {
        return;
    }
    modules.truncate(need as usize / size_of::<HMODULE>());
    for module in modules {
        // SAFETY: a loaded module's headers and import table are mapped and well-formed, or it would not have loaded.
        // The write replaces one pointer by another to a function of the same kind.
        unsafe {
            let base = module.0 as *const u8;
            let word = |at: usize| base.add(at).cast::<u32>().read_unaligned() as usize;
            let optional = word(0x3C) + 24;
            // The import table's entry in the directory of a 64-bit image.
            let mut import = word(optional + 112 + 8);
            if import == 0 {
                continue;
            }
            while word(import + 12) != 0 {
                let mut slot = base.add(word(import + 16)).cast::<usize>().cast_mut();
                while *slot != 0 {
                    let to = match *slot {
                        of if of == real => hooked as *const () as usize,
                        of if of == real_open => opened as *const () as usize,
                        _ => 0,
                    };
                    if to != 0 {
                        let mut old = 0;
                        if VirtualProtect(slot.cast(), 8, 4, &mut old) != 0 {
                            *slot = to;
                            VirtualProtect(slot.cast(), 8, old, &mut old);
                        }
                    }
                    slot = slot.add(1);
                }
                import += 20;
            }
        }
    }
}

/// From now on; modules that come later are looked for ten times a second.
pub fn start() {
    // SAFETY: ntdll is in every process.
    let real = unsafe {
        GetModuleHandleW(w!("ntdll.dll")).ok().and_then(|m| {
            let asks = GetProcAddress(m, s!("NtDeviceIoControlFile"))?;
            Some((asks, GetProcAddress(m, s!("NtOpenProcess"))?))
        })
    };
    let Some((real, open)) = real else { return };
    REAL.store(real as usize, Ordering::Release);
    REAL_OPEN.store(open as usize, Ordering::Release);
    patch();
    std::thread::spawn(|| loop {
        std::thread::sleep(Duration::from_millis(100));
        patch();
    });
}

/// What was sent since the last call: code, property, how often.
pub fn take() -> Vec<(u32, u32, u32)> {
    let seen = std::mem::take(&mut *SEEN.lock().unwrap());
    seen.into_iter().map(|((c, p), n)| (c, p, n)).collect()
}

/// As lines, with a word on the ones to disks, volumes and the mount manager.
pub fn told(seen: &[(u32, u32, u32)]) -> String {
    let mut out = String::new();
    for (code, property, times) in seen {
        let of = match code >> 16 {
            0x04 | 0x07 | 0x2D | 0x4D | 0x56 | 0x6D => {
                if allowed(*code, *property) {
                    "磁盘，在允许清单"
                } else {
                    "磁盘，不在允许清单 !!"
                }
            }
            _ => "其他设备",
        };
        let property = match *property {
            NO_PROPERTY => String::new(),
            p => format!(" 属性 {p}"),
        };
        out += &format!("0x{code:08X}{property} ×{times} {of}\n");
    }
    out
}

/// 03, "對磁碟允許的查詢".
fn allowed(code: u32, property: u32) -> bool {
    match code {
        QUERY_PROPERTY => matches!(property, 0 | 7),
        0x002D_1080 | 0x0007_0000 | 0x0007_00A0 | 0x0056_0000 | 0x004D_0008 | 0x006D_0008
        | 0x006D_0030 | 0x006D_0034 | 0x0007_0020 => true,
        _ => false,
    }
}
