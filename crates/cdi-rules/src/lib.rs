//! CrystalDiskInfo's rules for SATA (UPSTREAM.md): which maker's SSD it is, and what its SMART attributes then mean. Every maker
//! has others, and only there is it written down for so many. Nothing here asks a disk.
#![cfg(windows)]

/// The 512 bytes a disk gives of its attributes.
pub type Page = [u8; 512];

pub struct Disk<'a> {
    pub model: &'a str,
    pub firmware: &'a str,
    /// It has no platters that turn.
    pub ssd: bool,
    pub page: &'a Page,
}

/// What the rules make of a page. What they do not know is none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    /// Whose attributes these are, as [`name`] takes it.
    pub key: String,
    /// The maker, or who made its controller, is one they know. Not for a hard disk.
    pub known: bool,
    /// What is left of it, in percent.
    pub life: Option<u8>,
    pub hours: Option<u32>,
    pub starts: Option<u32>,
    /// In degrees Celsius.
    pub temperature: Option<i32>,
    /// In GiB.
    pub written: Option<u32>,
    pub read: Option<u32>,
    /// Written to its flash, which is more than it was given.
    pub nand: Option<u32>,
}

/// As in shim.cpp.
#[cfg(target_env = "msvc")]
#[repr(C)]
struct Said {
    key: [u16; 40],
    vendor: i32,
    life: i32,
    hours: i32,
    starts: i32,
    temperature: i32,
    written: i32,
    read: i32,
    nand: i32,
}

#[cfg(target_env = "msvc")]
extern "C" {
    fn cdi_rules_read(
        model: *const u16,
        firmware: *const u16,
        ssd: bool,
        page: *const u8,
        said: *mut Said,
    ) -> bool;
    fn cdi_rules_ssd_general() -> i32;
}

/// Only Microsoft's compiler takes the rules (build.rs).
#[cfg(not(target_env = "msvc"))]
pub fn read(_: &Disk) -> Option<Reading> {
    None
}

#[cfg(target_env = "msvc")]
pub fn read(disk: &Disk) -> Option<Reading> {
    let wide = |text: &str| {
        text.encode_utf16()
            .filter(|u| *u != 0)
            .chain([0])
            .collect::<Vec<_>>()
    };
    let (model, firmware) = (wide(disk.model), wide(disk.firmware));
    let mut said = Said {
        key: [0; 40],
        vendor: 0,
        life: 0,
        hours: 0,
        starts: 0,
        temperature: 0,
        written: 0,
        read: 0,
        nand: 0,
    };
    // SAFETY: both texts end with 0, the page is as long as is read of it, and `said` is as the other side has it. It keeps
    // none of them, has no state, and lets no exception out.
    let (done, general) = unsafe {
        let (model, firmware) = (model.as_ptr(), firmware.as_ptr());
        let done = cdi_rules_read(model, firmware, disk.ssd, disk.page.as_ptr(), &mut said);
        (done, cdi_rules_ssd_general())
    };
    let some = |n: i32| u32::try_from(n).ok();
    let key = said.key.split(|u| *u == 0).next().unwrap_or_default();
    done.then(|| Reading {
        key: String::from_utf16_lossy(key),
        known: said.vendor > general,
        life: u8::try_from(said.life).ok().filter(|l| *l <= 100),
        hours: some(said.hours),
        starts: some(said.starts),
        temperature: Some(said.temperature).filter(|t| (1..100).contains(t)),
        written: some(said.written),
        read: some(said.read),
        nand: some(said.nand),
    })
}

/// What an attribute is called in Chinese, if CrystalDiskInfo's translators have a name for it with this maker. It is never
/// another maker's. Where the file has two, it is the first, as CrystalDiskInfo itself takes it.
pub fn name(key: &str, id: u8) -> Option<&'static str> {
    let names = include_str!("../upstream/names.txt");
    let id = format!("{id:02X}=");
    let mut here = false;
    for line in names.lines() {
        if let Some(section) = line.strip_prefix('[') {
            here = section.split(']').next() == Some(key);
        } else if here {
            if let Some(name) = line.strip_prefix(&id) {
                return Some(name.trim());
            }
        }
    }
    None
}
