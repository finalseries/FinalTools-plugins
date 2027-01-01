//! Every question this program puts to a disk or a volume (SM-REQ-329, 330). A device is asked whether it is at work
//! before each of the others, by the same call that then asks, so that none can be put to one that sleeps. What is not in
//! [`Query`] cannot be asked, and `DeviceIoControl` is nowhere else in this program: a test looks for that.

use std::mem::{offset_of, size_of};

use windows::core::{BOOL, HSTRING};
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Ioctl::*;
use windows::Win32::System::Power::GetDevicePowerState;
use windows::Win32::System::IO::DeviceIoControl;

use super::super::rate::Taken;
use super::{lack, taken, Owned};
use crate::source::Lack;

/// What may be asked, apart from the state of its power and the free space: the list of the specification, without those
/// that are not needed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Query {
    /// Which of the disks it is.
    Number,
    Name,
    /// Whether it has to seek, which a hard disk does.
    Seeks,
    Size,
    /// On which disks a volume is.
    Extents,
    Performance,
    /// It has the disk itself answer: only while others use it (SPEC-ADAPTATIONS.md, C14).
    Temperature,
}

impl Query {
    pub const ALL: [Query; 7] = [
        Query::Number,
        Query::Name,
        Query::Seeks,
        Query::Size,
        Query::Extents,
        Query::Performance,
        Query::Temperature,
    ];

    /// The code, and the number of the property where there is one.
    pub const fn code(self) -> (u32, Option<u32>) {
        match self {
            Query::Number => (0x002d_1080, None),
            Query::Name => (0x002d_1400, Some(0)),
            Query::Seeks => (0x002d_1400, Some(7)),
            Query::Size => (0x0007_00a0, None),
            Query::Extents => (0x0056_0000, None),
            Query::Performance => (0x0007_0020, None),
            Query::Temperature => (0x002d_1400, Some(52)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    On,
    Asleep,
    Unknown,
}

impl Power {
    pub fn is_on(self) -> Result<(), Lack> {
        match self {
            Power::On => Ok(()),
            Power::Asleep => Err(Lack::Asleep),
            Power::Unknown => Err(Lack::SleepUnknown),
        }
    }
}

/// A disk or a volume, opened with no right to what is on it. It is not kept open: Windows would not let it be removed.
pub struct Device {
    own: Owned,
    #[cfg(feature = "trial")]
    path: String,
}

impl Device {
    /// `path` is one of the device itself, with no folder in it, so that no file system is asked.
    pub fn open(path: &str) -> Result<Device, Lack> {
        // SAFETY: the path outlives the call; the handle is closed by `Owned`.
        let opened = unsafe {
            CreateFileW(
                &HSTRING::from(path),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            )
        };
        opened.map_err(|e| lack(e.code())).map(|own| Device {
            own: Owned(own),
            #[cfg(feature = "trial")]
            path: path.to_owned(),
        })
    }

    pub fn power(&self) -> Power {
        #[cfg(feature = "trial")]
        if let Some(power) = crate::trial::power(&self.path) {
            return power;
        }
        let mut on = BOOL(0);
        // SAFETY: a place that outlives the call.
        let known = unsafe { GetDevicePowerState(self.own.0, &mut on) };
        match (known.as_bool(), on.as_bool()) {
            (true, true) => Power::On,
            (true, false) => Power::Asleep,
            (false, _) => Power::Unknown,
        }
    }

    /// `on` are the disks it is on, when it is a volume. The answer is in words, so that it is aligned, and with its
    /// length in bytes.
    fn ask(&self, query: Query, on: &[Device]) -> Result<(Vec<u64>, usize), Lack> {
        let (code, property) = query.code();
        // `STORAGE_PROPERTY_QUERY`: the property, that it is to be told and not only whether there is one, and nothing.
        let input = property.map(|p| [p, 0, 0]);
        let input = input
            .as_ref()
            .map(|i| (i.as_ptr().cast(), size_of_val(i) as u32));
        let mut out = vec![0_u64; 128];
        loop {
            if on.is_empty() {
                self.power().is_on()?;
            }
            on.iter().try_for_each(|disk| disk.power().is_on())?;
            #[cfg(feature = "trial")]
            crate::trial::asks(&self.path, code, property)?;
            let mut long = 0;
            // SAFETY: the buffers are as long as said and outlive the call, which waits for the answer.
            let asked = unsafe {
                DeviceIoControl(
                    self.own.0,
                    code,
                    input.map(|i| i.0),
                    input.map_or(0, |i| i.1),
                    Some(out.as_mut_ptr().cast()),
                    size_of_val(&out[..]) as u32,
                    Some(&mut long),
                    None,
                )
            };
            match asked {
                Ok(()) => return Ok((out, long as usize)),
                Err(e) if e.code() == ERROR_MORE_DATA.to_hresult() && query == Query::Extents => {
                    let words = words_for(out[0] as u32).filter(|words| *words > out.len());
                    out = vec![0; words.ok_or(Lack::Unreasonable)?];
                }
                // Nothing is in it, as in a reader of memory cards.
                Err(e) if e.code() == ERROR_NOT_READY.to_hresult() => {
                    return Err(Lack::NotProvided)
                }
                Err(e) => return Err(lack(e.code())),
            }
        }
    }

    pub fn number(&self) -> Result<u32, Lack> {
        let (out, long) = self.ask(Query::Number, &[])?;
        let of: STORAGE_DEVICE_NUMBER = whole(&out, long)?;
        Ok(of.DeviceNumber)
    }

    /// The maker's name and its own, as the device writes them, and the number it has to itself, which is empty when it
    /// says none. The number is only ever used to tell it from others, and is neither shown nor kept.
    pub fn name(&self) -> Result<Descriptor, Lack> {
        let (out, long) = self.ask(Query::Name, &[])?;
        let of = bytes(&out, long);
        let number = text_in(
            of,
            offset_of!(STORAGE_DEVICE_DESCRIPTOR, SerialNumberOffset),
        );
        let number = number.unwrap_or_default().iter().map(|b| u16::from(*b));
        let name = name_in(of).ok_or(Lack::Unreasonable)?;
        let at = offset_of!(STORAGE_DEVICE_DESCRIPTOR, BusType);
        let bus = of
            .get(at..at + 4)
            .and_then(|b| b.first_chunk())
            .map(|b| u32::from_le_bytes(*b));
        Ok(Descriptor {
            name,
            number: number.collect(),
            bus,
            revision: text_in(
                of,
                offset_of!(STORAGE_DEVICE_DESCRIPTOR, ProductRevisionOffset),
            )
            .unwrap_or_default()
            .iter()
            .map(|b| u16::from(*b))
            .collect(),
        })
    }

    pub fn seeks(&self) -> Result<bool, Lack> {
        let (out, long) = self.ask(Query::Seeks, &[])?;
        let of: DEVICE_SEEK_PENALTY_DESCRIPTOR = whole(&out, long)?;
        Ok(of.IncursSeekPenalty != 0)
    }

    /// In bytes.
    pub fn size(&self) -> Result<u64, Lack> {
        let (out, long) = self.ask(Query::Size, &[])?;
        let at = offset_of!(DISK_GEOMETRY_EX, DiskSize) / 8;
        match out[at] {
            size if long >= (at + 1) * 8 && size > 0 && size < 1 << 63 => Ok(size),
            _ => Err(Lack::Unreasonable),
        }
    }

    pub fn performance(&self) -> Result<(Performance, Taken), Lack> {
        let (asked, taken) = taken(|| self.ask(Query::Performance, &[]));
        let (out, long) = asked?;
        let of: DISK_PERFORMANCE = whole(&out, long)?;
        let performance = Performance {
            read: of.BytesRead as u64,
            written: of.BytesWritten as u64,
            idle: of.IdleTime as u64,
        };
        Ok((performance, taken))
    }

    pub fn temperature(&self) -> Result<Temperature, Lack> {
        let (out, long) = self.ask(Query::Temperature, &[])?;
        temperature(&whole(&out, long)?)
    }

    /// The numbers of the disks a volume is on. `on` are those it may be on.
    pub fn extents(&self, on: &[Device]) -> Result<Vec<u32>, Lack> {
        let (out, long) = self.ask(Query::Extents, on)?;
        let bytes = bytes(&out, long);
        let count = bytes.get(..4).ok_or(Lack::Unreasonable)?;
        let count = u32::from_le_bytes(count.try_into().unwrap_or_default());
        let first = offset_of!(VOLUME_DISK_EXTENTS, Extents);
        let of = |n: u32| {
            let at = first + n as usize * size_of::<DISK_EXTENT>();
            let number = bytes
                .get(at..at + size_of::<DISK_EXTENT>())?
                .first_chunk()?;
            Some(u32::from_le_bytes(*number))
        };
        let mut all = (0..count)
            .map(of)
            .collect::<Option<Vec<_>>>()
            .filter(|all| !all.is_empty())
            .ok_or(Lack::Unreasonable)?;
        all.sort_unstable();
        all.dedup();
        Ok(all)
    }
}

/// How many words the places of a volume take that are in so many parts, if that is not beyond all reason.
fn words_for(parts: u32) -> Option<usize> {
    let long = offset_of!(VOLUME_DISK_EXTENTS, Extents) + parts as usize * size_of::<DISK_EXTENT>();
    Some(long.div_ceil(8)).filter(|words| *words <= 1 << 16)
}

/// A text of a `STORAGE_DEVICE_DESCRIPTOR`, by the field that says where it is. None if it is not whole.
fn text_in(bytes: &[u8], field: usize) -> Option<&[u8]> {
    let at = u32::from_le_bytes(*bytes.get(field..)?.first_chunk()?);
    // It has none.
    if at == 0 {
        return Some(&[]);
    }
    let text = bytes.get(at as usize..)?;
    let end = text.iter().position(|b| *b == 0)?;
    Some(text[..end].trim_ascii())
}

/// The names in a `STORAGE_DEVICE_DESCRIPTOR`. None if it is not whole.
fn name_in(bytes: &[u8]) -> Option<Vec<u16>> {
    let parts = [
        text_in(bytes, offset_of!(STORAGE_DEVICE_DESCRIPTOR, VendorIdOffset))?,
        text_in(
            bytes,
            offset_of!(STORAGE_DEVICE_DESCRIPTOR, ProductIdOffset),
        )?,
    ];
    let parts = parts.iter().filter(|p| !p.is_empty());
    // ASCII by the standards; anything else is kept as the character of that number.
    let units = parts.map(|p| p.iter().map(|b| u16::from(*b)).collect::<Vec<_>>());
    Some(units.collect::<Vec<_>>().join(&u16::from(b' ')))
}

/// What a disk has done since it was first asked, by anybody. Times are in 100 ns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Performance {
    pub read: u64,
    pub written: u64,
    pub idle: u64,
}

/// All from the same device descriptor, without another request.
#[derive(Debug)]
pub struct Descriptor {
    pub name: Vec<u16>,
    pub number: Vec<u16>,
    pub bus: Option<u32>,
    pub revision: Vec<u16>,
}

/// In degrees Celsius.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Temperature {
    pub now: f64,
    /// From where on the disk itself warns of it.
    pub warning: Option<f64>,
}

fn temperature(of: &STORAGE_TEMPERATURE_DATA_DESCRIPTOR) -> Result<Temperature, Lack> {
    // A disk that does not measure it says that it does not, or 0.
    let degrees = |n: i16| (n != 0 && (-60..=150).contains(&n)).then(|| f64::from(n));
    // The first is of the disk as a whole.
    let now = match of.InfoCount {
        0 => None,
        _ => degrees(of.TemperatureInfo[0].Temperature),
    };
    Ok(Temperature {
        now: now.ok_or(Lack::NotProvided)?,
        warning: degrees(of.WarningTemperature),
    })
}

/// How large the volume is, and how much of it is free, in bytes: both for this account, where each has a share of its
/// own. `volume` is the name of its device, and `on` the disks it is on.
pub fn space(volume: &str, on: &[Device]) -> Result<(u64, u64), Lack> {
    if on.is_empty() {
        return Err(Lack::SleepUnknown);
    }
    on.iter().try_for_each(|disk| disk.power().is_on())?;
    #[cfg(feature = "trial")]
    crate::trial::asks(volume, 0, None)?;
    let (mut size, mut free) = (0, 0);
    // Not by its letter, which may be a network drive's by now.
    let root = HSTRING::from(format!(r"\\?\GLOBALROOT{volume}\"));
    // SAFETY: all outlive the call.
    unsafe { GetDiskFreeSpaceExW(&root, Some(&mut free), Some(&mut size), None) }
        .map_err(|e| lack(e.code()))?;
    if free > size {
        return Err(Lack::Unreasonable);
    }
    Ok((size, free))
}

/// How files are kept on that volume. Only of the kinds Windows itself knows.
pub fn format(volume: &str, on: &[Device]) -> Result<&'static str, Lack> {
    if on.is_empty() {
        return Err(Lack::SleepUnknown);
    }
    on.iter().try_for_each(|disk| disk.power().is_on())?;
    let mut name = [0_u16; 64];
    let root = HSTRING::from(format!(r"\\?\GLOBALROOT{volume}\"));
    // SAFETY: all outlive the call, and the buffer is as long as it says.
    unsafe { GetVolumeInformationW(&root, None, None, None, None, Some(&mut name)) }
        .map_err(|e| lack(e.code()))?;
    let name = String::from_utf16_lossy(name.split(|u| *u == 0).next().unwrap_or_default());
    ["NTFS", "ReFS", "exFAT", "FAT32", "FAT", "UDF", "CDFS"]
        .into_iter()
        .find(|known| *known == name)
        .ok_or(Lack::Unknown)
}

/// What a file takes there is a multiple of this. `folder` need not be there yet, only one that it is to be in.
pub fn unit(folder: &std::path::Path) -> Option<u64> {
    folder.ancestors().find_map(|folder| {
        let folder = HSTRING::from(folder.join("").as_os_str());
        let (mut sectors, mut bytes) = (0_u32, 0_u32);
        let (one, each) = (Some(&raw mut sectors), Some(&raw mut bytes));
        // SAFETY: all outlive the call.
        unsafe { GetDiskFreeSpaceW(&folder, one, each, None, None) }.ok()?;
        Some(u64::from(sectors) * u64::from(bytes)).filter(|unit| *unit > 0)
    })
}

/// The path to open a volume's device by.
pub fn volume_path(volume: &str) -> String {
    format!(r"\\?\GLOBALROOT{volume}")
}

fn bytes(out: &[u64], long: usize) -> &[u8] {
    let long = long.min(size_of_val(out));
    // SAFETY: a part of the buffer, which has no gaps and may be looked at as bytes.
    unsafe { std::slice::from_raw_parts(out.as_ptr().cast(), long) }
}

/// The structure Windows wrote, if it is there whole.
fn whole<T: Copy>(out: &[u64], long: usize) -> Result<T, Lack> {
    if long < size_of::<T>() || size_of::<T>() > size_of_val(out) || align_of::<T>() > 8 {
        return Err(Lack::Unreasonable);
    }
    // SAFETY: just checked to be long enough and aligned; the types this is called with hold only numbers.
    Ok(unsafe { out.as_ptr().cast::<T>().read() })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The table "對磁碟允許的查詢" of the specification: codes, and of properties 0 and 7 alone; and with C14 the
    /// temperature.
    #[test]
    fn nothing_is_asked_that_is_not_allowed() {
        for query in Query::ALL {
            let (code, property) = query.code();
            let allowed = [
                0x002d_1080,
                0x002d_1400,
                0x0007_0000,
                0x0007_00a0,
                0x0056_0000,
                0x0007_0020,
            ];
            assert!(allowed.contains(&code), "{query:?}");
            assert_eq!(property.is_some(), code == 0x002d_1400);
            assert!(property.is_none_or(|p| [0, 7, 52].contains(&p)));
        }
        // They are what Windows' own names stand for.
        let code = |q: Query| q.code().0;
        assert_eq!(code(Query::Number), IOCTL_STORAGE_GET_DEVICE_NUMBER);
        assert_eq!(code(Query::Name), IOCTL_STORAGE_QUERY_PROPERTY);
        assert_eq!(code(Query::Size), IOCTL_DISK_GET_DRIVE_GEOMETRY_EX);
        assert_eq!(code(Query::Extents), IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS);
        assert_eq!(code(Query::Performance), IOCTL_DISK_PERFORMANCE);
        assert_eq!(Query::Name.code().1, Some(StorageDeviceProperty.0 as u32));
        let seeks = StorageDeviceSeekPenaltyProperty.0 as u32;
        assert_eq!(Query::Seeks.code().1, Some(seeks));
        let temperature = StorageDeviceTemperatureProperty.0 as u32;
        assert_eq!(Query::Temperature.code().1, Some(temperature));
    }

    #[test]
    fn a_disk_that_does_not_measure_has_no_temperature() {
        let mut of = STORAGE_TEMPERATURE_DATA_DESCRIPTOR::default();
        assert_eq!(temperature(&of), Err(Lack::NotProvided));
        (of.InfoCount, of.WarningTemperature) = (1, 82);
        for odd in [0, i16::MIN, 500] {
            of.TemperatureInfo[0].Temperature = odd;
            assert_eq!(temperature(&of), Err(Lack::NotProvided));
        }
        of.TemperatureInfo[0].Temperature = 43;
        let is = Temperature {
            now: 43.,
            warning: Some(82.),
        };
        assert_eq!(temperature(&of), Ok(is));
        of.WarningTemperature = i16::MIN;
        assert_eq!(temperature(&of).unwrap().warning, None);
    }

    /// The ways to ask a device there are in Windows' libraries, and ways to have something else ask one.
    #[test]
    fn devices_are_asked_nowhere_else() {
        const NEVER: [&str; 11] = [
            "NtDeviceIoControlFile",
            "SHGetFileInfo",
            "SHGetStockIconInfo",
            "GetDriveType",
            "GetVolumePathName",
            "PdhOpen",
            "PdhAdd",
            "CoCreateInstance",
            "IWbem",
            "ReadDirectoryChanges",
            "nvml",
        ];
        const HERE: [&str; 4] = [
            "DeviceIoControl",
            "GetDiskFreeSpace",
            "GetVolumeInformation",
            "GetDevicePowerState",
        ];
        fn look(folder: &std::path::Path, found: &mut Vec<String>) {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    look(&path, found);
                    continue;
                }
                // The driver for the temperature of the processor is none of a disk or a card.
                let is_here = ["metrics/sys/device.rs", "heat/driver.rs"]
                    .iter()
                    .any(|name| path.ends_with(name));
                let text = std::fs::read(&path).unwrap();
                let text = String::from_utf8_lossy(&text).replace("\r\n", "\n");
                let text = text.split("#[cfg(test)]\nmod tests").next().unwrap();
                let not = NEVER.iter().chain(HERE.iter().filter(|_| !is_here));
                for name in not.filter(|n| text.contains(**n)) {
                    found.push(format!("{}: {name}", path.display()));
                }
            }
        }
        let mut found = Vec::new();
        let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        look(&source, &mut found);
        assert!(found.is_empty(), "{found:#?}");
    }

    #[test]
    fn a_name_is_whole_or_none() {
        let of = |maker: u32, name: u32, text: &[u8]| {
            let mut out = vec![0; 40];
            out[12..16].copy_from_slice(&maker.to_le_bytes());
            out[16..20].copy_from_slice(&name.to_le_bytes());
            out.extend(text);
            let units = name_in(&out);
            units.map(|u| String::from_utf16(&u).unwrap())
        };
        assert_eq!(of(40, 43, b"A \0Disk\0").as_deref(), Some("A Disk"));
        assert_eq!(of(0, 40, b"Disk\0").as_deref(), Some("Disk"));
        assert_eq!(of(0, 0, b"").as_deref(), Some(""));
        // Without its end, and beyond what there is.
        assert_eq!(of(0, 40, b"Disk"), None);
        assert_eq!(of(40, 60, b"A\0"), None);
        assert_eq!(name_in(&[0; 19]), None);
    }

    #[test]
    fn a_volume_in_many_parts_has_room() {
        // Forty-two fit in the first try.
        assert_eq!(words_for(42), Some(127));
        assert_eq!(words_for(43), Some(130));
        assert_eq!(words_for(u32::MAX), None);
    }

    #[test]
    fn what_is_cut_short_is_unreasonable() {
        let out = [1; 128];
        assert_eq!(
            whole::<STORAGE_DEVICE_NUMBER>(&out, 8).err(),
            Some(Lack::Unreasonable)
        );
        assert!(whole::<STORAGE_DEVICE_NUMBER>(&out, 12).is_ok());
    }
}
