//! Every question this crate puts to a disk. What is not in [`Query`] cannot be asked, and `DeviceIoControl` is nowhere
//! else. The disk is opened with no right to what is on it, and asked whether it is at work before each question.

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use windows::core::{BOOL, HSTRING, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::Properties::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Ioctl::GUID_DEVINTERFACE_DISK;
use windows::Win32::System::Power::GetDevicePowerState;
use windows::Win32::System::IO::DeviceIoControl;

/// `IOCTL_STORAGE_QUERY_PROPERTY`
const PROPERTY: u32 = 0x002d_1400;
/// `IOCTL_STORAGE_PREDICT_FAILURE`
const PREDICT: u32 = 0x002d_1100;
/// `IOCTL_STORAGE_GET_DEVICE_NUMBER`
const NUMBER: u32 = 0x002d_1080;
/// `IOCTL_DISK_GET_DRIVE_GEOMETRY_EX`
const SIZE: u32 = 0x0007_00a0;
/// `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS`
const EXTENTS: u32 = 0x0056_0000;
/// Of a `STORAGE_PROTOCOL_SPECIFIC_DATA`.
const PROTOCOL: usize = 40;
/// Of what comes before it, in the question and in the answer.
const BEFORE: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Query {
    /// Model, firmware and bus. The serial number is in the answer, and goes no further than [`identity`].
    Name,
    Size,
    Temperature,
    /// Whether the disk expects to fail, and 512 bytes of its maker's: for SATA, its SMART attributes.
    Predict,
    /// The health log of NVMe, of the whole controller.
    NvmeController,
    /// The same of this disk alone, which few have.
    NvmeDisk,
    /// Whether the disk has platters that turn: it then takes time to seek.
    Seeks,
    /// A page of the device statistics of SATA.
    AtaStatistics(u8),
}

impl Query {
    /// Without those whose answers have a place of their own in a report.
    pub const ALL: [Query; 9] = [
        Query::Temperature,
        Query::Predict,
        Query::NvmeController,
        Query::NvmeDisk,
        Query::Seeks,
        // Which there are, then general, errors, temperature and what is left of an SSD.
        Query::AtaStatistics(0),
        Query::AtaStatistics(1),
        Query::AtaStatistics(5),
        Query::AtaStatistics(7),
    ];

    /// What there is to ask of a disk on this bus. Others than these, such as USB, are not known to take it. `by_hand`: the
    /// person asked for it. What is not known to leave a hard disk asleep that stopped by itself waits for that.
    pub fn of(bus: Bus, by_hand: bool) -> &'static [Query] {
        match bus {
            Bus::Nvme => &[Query::NvmeController, Query::NvmeDisk, Query::Temperature],
            _ if !by_hand => &[],
            Bus::Sata => &[
                Query::Predict,
                Query::Seeks,
                Query::AtaStatistics(7),
                Query::Temperature,
            ],
            Bus::Other(_) => &[Query::Temperature],
        }
    }

    /// The property, and for a protocol which it is, what kind of data, of what number and which part.
    fn property(self) -> Option<(u32, Option<[u32; 4]>)> {
        Some(match self {
            Query::Name => (0, None),
            Query::Temperature => (52, None),
            Query::Seeks => (7, None),
            Query::Size | Query::Predict => return None,
            // `ProtocolTypeNvme`, `NVMeDataTypeLogPage`, `NVME_LOG_PAGE_HEALTH_INFO`
            Query::NvmeController => (49, Some([3, 2, 2, 0])),
            Query::NvmeDisk => (50, Some([3, 2, 2, 0])),
            // `ProtocolTypeAta`, `AtaDataTypeLogPage`, the log of device statistics
            Query::AtaStatistics(page) => (50, Some([2, 2, 4, page.into()])),
        })
    }

    fn code(self) -> u32 {
        match self {
            Query::Predict => PREDICT,
            Query::Size => SIZE,
            _ => PROPERTY,
        }
    }

    /// What is sent: a `STORAGE_PROPERTY_QUERY` or nothing.
    fn input(self) -> Vec<u8> {
        let Some((property, protocol)) = self.property() else {
            return Vec::new();
        };
        let words = |all: &[u32]| all.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>();
        let Some([kind, data, number, part]) = protocol else {
            return words(&[property, 0, 0]);
        };
        // Where the data is to be, from the start of this structure, and its length.
        words(&[
            property,
            0,
            kind,
            data,
            number,
            part,
            PROTOCOL as u32,
            512,
            0,
            0,
            0,
            0,
        ])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Bus {
    Nvme,
    Sata,
    /// As `STORAGE_BUS_TYPE` counts them.
    Other(u32),
}

/// Why there is no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Lack {
    /// It sleeps, and was not woken.
    Asleep,
    /// Windows does not say whether it sleeps.
    SleepUnknown,
    Denied,
    /// The disk or its driver has no answer to this.
    NotProvided,
    /// It is not there any more.
    Gone,
    /// The answer is not what it has to be.
    Unreasonable,
    /// Another error of Windows'.
    Other(u32),
}

fn lack(why: &windows::core::Error) -> Lack {
    let code = why.code();
    let is = |all: &[WIN32_ERROR]| all.iter().any(|e| e.to_hresult() == code);
    if is(&[ERROR_ACCESS_DENIED]) {
        Lack::Denied
    } else if is(&[
        ERROR_INVALID_FUNCTION,
        ERROR_NOT_SUPPORTED,
        ERROR_INVALID_PARAMETER,
    ]) {
        Lack::NotProvided
    } else if is(&[
        ERROR_FILE_NOT_FOUND,
        ERROR_PATH_NOT_FOUND,
        ERROR_DEVICE_NOT_CONNECTED,
        ERROR_NO_SUCH_DEVICE,
    ]) {
        Lack::Gone
    } else {
        Lack::Other(code.0 as u32 & 0xffff)
    }
}

/// Who it is, without its serial number.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    pub model: String,
    pub firmware: String,
    pub bus: Bus,
    pub removable: bool,
}

/// A disk that is there, by the list Windows keeps of what is plugged in. No disk is asked for any of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    /// What it is opened by. It may have the disk's serial number in it.
    pub path: String,
    /// When it was plugged in, in 100 ns since 1601: another one in the same place has another.
    pub since: u64,
    /// As Windows' device manager shows it.
    pub name: String,
    /// What it hangs on, by Windows' name for that.
    pub controller: String,
}

pub fn disks() -> Result<Vec<Found>, Lack> {
    let of = |path: String| {
        let node = interface_node(&path).unwrap_or_default();
        let bytes = |key| property(&node, key).unwrap_or_default();
        let since = bytes(&DEVPKEY_Device_LastArrivalDate);
        Found {
            since: since.first_chunk().map_or(0, |b| u64::from_le_bytes(*b)),
            name: plain(&wide(&bytes(&DEVPKEY_Device_FriendlyName))),
            controller: wide(&bytes(&DEVPKEY_Device_Parent)),
            path,
        }
    };
    Ok(paths()?.into_iter().map(of).collect())
}

fn paths() -> Result<Vec<String>, Lack> {
    const PRESENT: CM_GET_DEVICE_INTERFACE_LIST_FLAGS = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
    // One may come between the two calls.
    for _ in 0..8 {
        let mut length = 0;
        let (kind, of) = (&GUID_DEVINTERFACE_DISK, PCWSTR::null());
        // SAFETY: the buffer is as long as said, and all outlive the calls.
        let (asked, all) = unsafe {
            let asked = CM_Get_Device_Interface_List_SizeW(&mut length, kind, of, PRESENT);
            if asked != CR_SUCCESS {
                return Err(Lack::Other(asked.0));
            }
            let mut all = vec![0; length as usize + 1];
            let asked = CM_Get_Device_Interface_ListW(kind, of, &mut all, PRESENT);
            (asked, all)
        };
        match asked {
            CR_SUCCESS => {
                let all = all.split(|u| *u == 0).filter(|p| !p.is_empty());
                return Ok(all.map(String::from_utf16_lossy).collect());
            }
            CR_BUFFER_SMALL => {}
            why => return Err(Lack::Other(why.0)),
        }
    }
    Err(Lack::Unreasonable)
}

/// The device an interface belongs to, as Windows names it.
fn interface_node(path: &str) -> Option<String> {
    let (mut out, mut kind) = ([0_u8; 1024], DEVPROPTYPE::default());
    let mut size = out.len() as u32;
    // SAFETY: the buffer is as long as said, and all outlive the call.
    let asked = unsafe {
        let (path, key) = (HSTRING::from(path), &DEVPKEY_Device_InstanceId);
        let to = Some(out.as_mut_ptr());
        CM_Get_Device_Interface_PropertyW(&path, key, &mut kind, to, &mut size, 0)
    };
    (asked == CR_SUCCESS).then(|| wide(&out[..size as usize]))
}

fn property(node: &str, key: &DEVPROPKEY) -> Option<Vec<u8>> {
    let (mut out, mut kind, mut at) = ([0_u8; 1024], DEVPROPTYPE::default(), 0);
    let mut size = out.len() as u32;
    // SAFETY: the buffer is as long as said, and all outlive the calls.
    let asked = unsafe {
        let node = HSTRING::from(node);
        if CM_Locate_DevNodeW(&mut at, &node, CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
            return None;
        }
        let to = Some(out.as_mut_ptr());
        CM_Get_DevNode_PropertyW(at, key, &mut kind, to, &mut size, 0)
    };
    (asked == CR_SUCCESS).then(|| out[..size as usize].to_vec())
}

fn wide(of: &[u8]) -> String {
    let units = of.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b));
    let units: Vec<_> = units.take_while(|u| *u != 0).collect();
    String::from_utf16_lossy(&units)
}

/// What a device writes is shown to the person, so nothing in it may move the text around it.
fn plain(text: &str) -> String {
    // Of what turns the direction of a text around.
    let turns = |c: char| matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let text = text.replace(|c: char| c.is_control() || turns(c), " ");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The letters there are, each with the numbers of the disks it is on. Windows knows that by itself: no disk is asked.
pub fn letters() -> Vec<(char, Vec<u32>)> {
    // SAFETY: nothing is handed over.
    let all = unsafe { GetLogicalDrives() };
    let letters = ('A'..='Z').enumerate().filter(|(n, _)| all >> n & 1 != 0);
    let on = |(_, letter): (usize, char)| {
        // SAFETY: the text outlives the call.
        let kind = unsafe { GetDriveTypeW(&HSTRING::from(format!("{letter}:\\"))) };
        // `DRIVE_REMOVABLE` and `DRIVE_FIXED`
        if !matches!(kind, 2 | 3) {
            return None;
        }
        let volume = open(&format!(r"\\.\{letter}:")).ok()?;
        Some((letter, extents(&control(&volume, EXTENTS, &[]).ok()?)?))
    };
    letters.filter_map(on).collect()
}

/// The disks in a `VOLUME_DISK_EXTENTS`.
fn extents(of: &[u8]) -> Option<Vec<u32>> {
    let count = word(of, 0)? as usize;
    let on = (0..count).map(|n| word(of, n.checked_mul(24)?.checked_add(8)?));
    let mut on = on.collect::<Option<Vec<_>>>()?;
    on.sort_unstable();
    on.dedup();
    Some(on)
}

/// With no right to what is on it.
fn open(path: &str) -> Result<OwnedHandle, Lack> {
    // SAFETY: the path outlives the call, and the handle is owned at once.
    unsafe {
        let all = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
        let plain = FILE_FLAGS_AND_ATTRIBUTES(0);
        let path = HSTRING::from(path);
        let own = CreateFileW(&path, 0, all, None, OPEN_EXISTING, plain, None);
        Ok(OwnedHandle::from_raw_handle(own.map_err(|e| lack(&e))?.0))
    }
}

fn control(to: &OwnedHandle, code: u32, input: &[u8]) -> Result<Vec<u8>, Lack> {
    // In words, so that it is aligned.
    let mut out = [0_u64; 256];
    let mut long = 0;
    // SAFETY: the buffers are as long as said and outlive the call, which waits for the answer.
    unsafe {
        DeviceIoControl(
            HANDLE(to.as_raw_handle()),
            code,
            (!input.is_empty()).then(|| input.as_ptr().cast()),
            input.len() as u32,
            Some(out.as_mut_ptr().cast()),
            size_of_val(&out) as u32,
            Some(&mut long),
            None,
        )
    }
    .map_err(|e| lack(&e))?;
    let bytes = out.iter().flat_map(|w| w.to_ne_bytes());
    Ok(bytes.take(long as usize).collect())
}

/// A disk, opened with no right to what is on it.
pub struct Disk {
    own: OwnedHandle,
    /// Whether it may be asked although it sleeps.
    wake: bool,
}

impl Disk {
    /// `path` is one of [`disks`]. With `wake` it is asked even if it sleeps, which wakes it.
    pub fn open(path: &str, wake: bool) -> Result<Disk, Lack> {
        let own = open(path)?;
        Ok(Disk { own, wake })
    }

    /// Whether Windows has it at work. A disk that stopped by a clock of its own is at work to Windows.
    pub fn awake(&self) -> Result<(), Lack> {
        let mut on = BOOL(0);
        // SAFETY: the handle is open, and the answer has its place.
        let known = unsafe { GetDevicePowerState(HANDLE(self.own.as_raw_handle()), &mut on) };
        match (known.as_bool(), on.as_bool()) {
            (true, true) => Ok(()),
            (true, false) => Err(Lack::Asleep),
            (false, _) => Err(Lack::SleepUnknown),
        }
    }

    fn ask(&self, query: Query) -> Result<Vec<u8>, Lack> {
        if !self.wake {
            self.awake()?;
        }
        control(&self.own, query.code(), &query.input())
    }

    /// Which of the disks it is, as Windows counts them. Windows knows that by itself, so it is asked of one that sleeps too.
    pub fn number(&self) -> Option<u32> {
        word(&control(&self.own, NUMBER, &[]).ok()?, 4)
    }

    /// In bytes.
    pub fn size(&self) -> Option<u64> {
        let of = self.ask(Query::Size).ok()?;
        // After the `DISK_GEOMETRY`.
        let size = u64::from_le_bytes(*of.get(24..)?.first_chunk()?);
        (size > 0 && size < 1 << 63).then_some(size)
    }

    pub fn identity(&self) -> Result<Identity, Lack> {
        identity(&self.ask(Query::Name)?).ok_or(Lack::Unreasonable)
    }

    /// The answer without what is around it, and how long it took in microseconds. [`Query::Name`] is not for this: its
    /// answer has the serial number in it.
    pub fn answer(&self, query: Query) -> Answer {
        let began = Instant::now();
        let bytes = match query {
            Query::Name => Err(Lack::NotProvided),
            _ => self.ask(query),
        };
        let took = began.elapsed().as_micros() as u64;
        let data = bytes.and_then(|b| match query.property() {
            Some((_, Some(protocol))) => page(&b, protocol).ok_or(Lack::Unreasonable),
            _ => Ok(b),
        });
        Answer { query, took, data }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    pub query: Query,
    pub took: u64,
    pub data: Result<Vec<u8>, Lack>,
}

fn word(of: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*of.get(at..)?.first_chunk()?))
}

/// The 512 bytes in a `STORAGE_PROTOCOL_DATA_DESCRIPTOR`, if it says that they are what was asked for.
fn page(of: &[u8], asked: [u32; 4]) -> Option<Vec<u8>> {
    let whole = (BEFORE + PROTOCOL) as u32;
    let right = word(of, 0)? == whole
        && word(of, 4)? == whole
        // Of what kind, of what number and which part.
        && (0..4).all(|i| word(of, BEFORE + 4 * i) == Some(asked[i]));
    let (at, long) = (word(of, BEFORE + 16)? as usize, word(of, BEFORE + 20)?);
    if !right || at < PROTOCOL || long < 512 {
        return None;
    }
    let at = at.checked_add(BEFORE)?;
    Some(of.get(at..at.checked_add(512)?)?.to_vec())
}

/// From a `STORAGE_DEVICE_DESCRIPTOR`.
fn identity(of: &[u8]) -> Option<Identity> {
    let of = of.get(..word(of, 4)? as usize)?;
    let end = |at: usize| Some(at + of.get(at..)?.iter().position(|b| *b == 0)?);
    // Where the serial number is, if it has one. What reaches into it is not read, whatever it is said to be.
    let serial = match word(of, 24)? as usize {
        at if at == 0 || at >= of.len() => 0..0,
        at => at..end(at).unwrap_or(of.len()),
    };
    let text = |field: usize| {
        let at = word(of, field)? as usize;
        if at == 0 {
            return Some(String::new());
        }
        let end = end(at)?;
        if at < serial.end && serial.start <= end {
            return None;
        }
        let text = &of[at..end];
        let text: String = text.iter().map(|b| char::from(*b)).collect();
        Some(plain(&text))
    };
    let (maker, product) = (text(12)?, text(16)?);
    Some(Identity {
        model: format!("{maker} {product}").trim().to_string(),
        firmware: text(20)?,
        bus: match word(of, 28)? {
            17 => Bus::Nvme,
            3 | 11 => Bus::Sata,
            other => Bus::Other(other),
        },
        removable: *of.get(10)? != 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(kind: u32, data: u32, at: u32, long: u32) -> Vec<u8> {
        let words = [48, 48, kind, data, 2, 0, at, long, 0, 0, 0, 0];
        // The fields of the structure itself, where `input` puts them too.
        let mut all: Vec<u8> = words.iter().flat_map(|w: &u32| w.to_le_bytes()).collect();
        all.extend([7; 512]);
        all
    }

    #[test]
    fn a_page_is_taken_only_if_it_is_the_one_asked_for() {
        let asked = [3, 2, 2, 0];
        assert_eq!(page(&answer(3, 2, 40, 512), asked), Some(vec![7; 512]));
        let mut other_log = answer(3, 2, 40, 512);
        other_log[16] = 1;
        for wrong in [
            answer(2, 2, 40, 512),
            answer(3, 1, 40, 512),
            answer(3, 2, 8, 512),
            other_log,
            answer(3, 2, 41, 512),
            answer(3, 2, u32::MAX, 512),
            answer(3, 2, 40, 0),
            answer(3, 2, 40, 512)[..500].to_vec(),
            Vec::new(),
        ] {
            assert_eq!(page(&wrong, asked), None);
        }
    }

    #[test]
    fn no_question_writes_or_asks_for_a_right() {
        // Bits 14 and 15 of a code are the right it needs: none.
        assert_eq!((PROPERTY | PREDICT | NUMBER | SIZE | EXTENTS) >> 14 & 3, 0);
        for query in Query::ALL {
            let input = query.input();
            // `PropertyStandardQuery`, never `PropertySetQuery`-like ones.
            assert!(input.is_empty() || word(&input, 4) == Some(0));
        }
    }

    #[test]
    fn a_name_has_no_serial_number_and_nothing_that_moves_text() {
        let mut of = vec![0; 40];
        of[28] = 17;
        for (field, text) in [
            (12, "ACME "),
            (16, "Fast\u{1b}One"),
            (20, "1.0"),
            (24, "SECRET"),
        ] {
            of[field] = of.len() as u8;
            of.extend(text.bytes().chain([0]));
        }
        of[4] = of.len() as u8;
        let made = of.clone();
        let of = identity(&of).unwrap();
        assert_eq!(
            (of.model.as_str(), of.firmware.as_str()),
            ("ACME Fast One", "1.0")
        );
        assert_eq!(of.bus, Bus::Nvme);
        assert!(!serde_json::to_string(&of).unwrap().contains("SECRET"));
        assert_eq!(identity(&[0; 20]), None);
        // The firmware is said to be where the serial number is, or runs into it, or has no end.
        for (at, to) in [(20, made[24]), (20, made[24] + 2), (4, made[24] - 1)] {
            let mut odd = made.clone();
            odd[at] = to;
            assert_eq!(identity(&odd), None);
        }
        let mut odd = made.clone();
        odd[usize::from(made[24]) - 1] = b'1';
        assert_eq!(identity(&odd), None);
        assert_eq!(plain(" a\u{202e}b\tc "), "a b c");
    }

    #[test]
    fn a_volume_says_on_which_disks_it_is() {
        let words = [
            3, 0, 2, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0_u32,
        ];
        let of: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        assert_eq!(extents(&of), Some(vec![1, 2]));
        assert_eq!(extents(&of[..50]), None);
        assert_eq!(extents(&[0xff; 64]), None);
    }
}
