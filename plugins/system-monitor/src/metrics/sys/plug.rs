//! Which disks, volumes and cards are there, from the list Windows keeps of what is plugged in. No device is asked for
//! any of this.

use windows::core::{GUID, HSTRING, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::Properties::*;
use windows::Win32::Foundation::{DEVPROPKEY, ERROR_SUCCESS};
use windows::Win32::Storage::FileSystem::{GetFullPathNameW, QueryDosDeviceW};
use windows::Win32::System::Ioctl::{GUID_DEVINTERFACE_DISK, GUID_DEVINTERFACE_VOLUME};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};

use super::super::outside::{Outside, SHORT};
use super::device::Power;
use crate::source::Lack;

/// `GUID_DISPLAY_DEVICE_ARRIVAL`, of ntddvdeo.h.
const CARDS: GUID = GUID::from_u128(0x1ca05180_a699_450a_9a0c_de4fbe3ddd89);
/// `DEVPKEY_Gpu_Luid`, of ntddvdeo.h: the number the graphics kernel has for the card.
const CARD_NUMBER: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0x60b193cb_5276_4d0f_96fc_f173abad3ec6),
    pid: 2,
};

/// What is the same as long as it is the same device, plugged in the same time (SM-EDGE-309).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Plugged {
    /// The path to open it by.
    pub path: String,
    /// When it was plugged in or found, in 100 ns since 1601.
    pub since: u64,
}

/// How far the path says which device it is, for whoever has to tell it at another time too (SM-REQ-1012).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum By {
    /// A number it has to itself is in the path.
    Itself,
    /// It is the one in that place, and not made to be taken out.
    Place,
    /// It is the one in that place until it is taken out.
    Now,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Disk {
    pub plugged: Plugged,
    /// The number Windows' partition manager has given it, which the names of its volumes have in them.
    pub mark: Option<String>,
    pub by: By,
}

/// A volume with a letter, on a disk of this computer.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Volume {
    pub letter: char,
    /// `\Device\HarddiskVolume3`
    pub device: String,
    /// The path of its interface, which says on which disk it seems to be.
    pub path: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub plugged: Plugged,
    /// As in Windows' device manager.
    pub node: String,
    pub number: u64,
    pub name: Outside,
    pub by: By,
}

fn text(units: &[u16]) -> String {
    let end = units.iter().position(|u| *u == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

/// The paths of all that are there of a kind.
fn paths(kind: &GUID) -> Result<Vec<String>, Lack> {
    const PRESENT: CM_GET_DEVICE_INTERFACE_LIST_FLAGS = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
    // One may come between the two calls.
    for _ in 0..8 {
        let mut length = 0;
        // SAFETY: the buffer is as long as said, and all outlive the calls.
        let (asked, all) = unsafe {
            let of = PCWSTR::null();
            if CM_Get_Device_Interface_List_SizeW(&mut length, kind, of, PRESENT) != CR_SUCCESS {
                return Err(Lack::Unknown);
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
            _ => return Err(Lack::Unknown),
        }
    }
    Err(Lack::Unknown)
}

/// The device an interface belongs to, as Windows' device manager names it.
fn node(path: &str) -> Result<String, CONFIGRET> {
    let mut id = [0_u16; 512];
    let (mut kind, mut size) = (DEVPROPTYPE::default(), size_of_val(&id) as u32);
    // SAFETY: the buffer is as long as said, and all outlive the call.
    let asked = unsafe {
        CM_Get_Device_Interface_PropertyW(
            &HSTRING::from(path),
            &DEVPKEY_Device_InstanceId,
            &mut kind,
            Some(id.as_mut_ptr().cast()),
            &mut size,
            0,
        )
    };
    match asked {
        CR_SUCCESS => Ok(text(&id)),
        why => Err(why),
    }
}

/// A property of the device, in at most N words of eight bytes, and its length in bytes.
fn property<const N: usize>(node: &str, key: &DEVPROPKEY) -> Result<([u64; N], usize), CONFIGRET> {
    let mut out = [0_u64; N];
    let (mut kind, mut size, mut at) = (DEVPROPTYPE::default(), size_of_val(&out) as u32, 0);
    // SAFETY: the buffer is as long as said, and all outlive the calls.
    let asked = unsafe {
        let located = CM_Locate_DevNodeW(&mut at, &HSTRING::from(node), CM_LOCATE_DEVNODE_NORMAL);
        if located != CR_SUCCESS {
            return Err(located);
        }
        CM_Get_DevNode_PropertyW(
            at,
            key,
            &mut kind,
            Some(out.as_mut_ptr().cast()),
            &mut size,
            0,
        )
    };
    match asked {
        CR_SUCCESS => Ok((out, size as usize)),
        why => Err(why),
    }
}

/// None of one that was unplugged since it was listed. What else there is to say against it says nothing of whether it is
/// there.
fn if_there<T>(of: Result<T, CONFIGRET>) -> Result<Option<T>, Lack> {
    match of {
        Ok(of) => Ok(Some(of)),
        Err(CR_NO_SUCH_DEVICE_INTERFACE | CR_NO_SUCH_DEVNODE) => Ok(None),
        Err(_) => Err(Lack::Unknown),
    }
}

fn since(node: &str) -> u64 {
    property::<1>(node, &DEVPKEY_Device_LastArrivalDate).map_or(0, |(at, _)| at[0])
}

/// By the name Windows' device manager has for it: `bus\kind\number`. The number is the device's own unless its second
/// letter is `&`, and then it is where the device is.
fn by(node: &str) -> By {
    let number = node.rsplit('\\').next().unwrap_or_default();
    let has_own = number.chars().nth(1).is_some_and(|c| c != '&');
    if has_own {
        return By::Itself;
    }
    match property::<1>(node, &DEVPKEY_Device_RemovalPolicy) {
        // `CM_REMOVAL_POLICY_EXPECT_NO_REMOVAL`
        Ok((policy, _)) if policy[0] == 1 => By::Place,
        _ => By::Now,
    }
}

pub fn disks() -> Result<Vec<Disk>, Lack> {
    let of = |path: String| {
        let node = node(&path).ok();
        Disk {
            mark: node.as_deref().and_then(mark),
            by: node.as_deref().map_or(By::Now, by),
            plugged: Plugged {
                since: node.as_deref().map_or(0, since),
                path,
            },
        }
    };
    Ok(paths(&GUID_DEVINTERFACE_DISK)?
        .into_iter()
        .map(of)
        .collect())
}

fn mark(node: &str) -> Option<String> {
    let key = format!(r"SYSTEM\CurrentControlSet\Enum\{node}\Device Parameters\Partmgr");
    let mut mark = [0_u16; 64];
    let mut size = size_of_val(&mark) as u32;
    // SAFETY: the buffer is as long as said, and all outlive the call.
    let asked = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            &HSTRING::from(key),
            windows::core::w!("DiskId"),
            RRF_RT_REG_SZ,
            None,
            Some(mark.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    (asked == ERROR_SUCCESS)
        .then(|| text(&mark))
        .filter(|m| m.len() > 8)
}

/// What a name of the drives' kind stands for now.
fn stands_for(name: &str) -> Option<String> {
    let mut out = [0; 1024];
    // SAFETY: both outlive the call.
    let long = unsafe { QueryDosDeviceW(&HSTRING::from(name), Some(&mut out)) };
    (long > 0).then(|| text(&out))
}

/// A whole path: with a drive, or of another computer. One of Windows' own kind is none that people have.
pub fn is_whole(path: &[u16]) -> bool {
    let is = |unit: &u16, any: &[u8]| any.iter().any(|b| *unit == u16::from(*b));
    let has_drive = matches!(path, [drive, colon, back, _, ..]
        if u8::try_from(*drive).is_ok_and(|d| d.is_ascii_alphabetic()) && is(colon, b":") && is(back, br"\/"));
    let is_network = matches!(path, [one, two, first, ..]
        if is(one, br"\") && is(two, br"\") && !is(first, br"\/?."));
    (has_drive || is_network) && !path.iter().any(|u| *u < 32 || is(u, b"\""))
}

/// The path by the name of the device it leads to, as [`super::file`] takes them. It is only worked out from its letters
/// and those of the drives: nothing is opened. None of one that is not whole, or of a drive that is not there.
pub fn native(path: &[u16]) -> Option<Vec<u16>> {
    const BACK: u16 = b'\\' as u16;
    let mut path = straight(path)?;
    // A drive may stand for a folder of another.
    for _ in 0..4 {
        if let [BACK, BACK, rest @ ..] = &path[..] {
            let mut out: Vec<u16> = r"\Device\Mup\".encode_utf16().collect();
            out.extend(rest);
            return Some(out);
        }
        let [drive, colon, rest @ ..] = &path[..] else {
            return None;
        };
        let drive = u8::try_from(*drive).ok().filter(u8::is_ascii_alphabetic)?;
        if *colon != u16::from(b':') || rest.first() != Some(&BACK) {
            return None;
        }
        let of = stands_for(&format!("{}:", char::from(drive)))?;
        let (of, is_native) = match of.strip_prefix(r"\??\") {
            Some(of) => (
                of.replacen("UNC\\", r"\\", usize::from(of.starts_with("UNC\\"))),
                false,
            ),
            None => (of, true),
        };
        let mut new: Vec<u16> = of.trim_end_matches('\\').encode_utf16().collect();
        new.extend(rest);
        if is_native {
            return Some(new);
        }
        path = new;
    }
    None
}

/// Without `.` and `..`, without blanks at the end of names, and with strokes of one kind: what Windows makes of a path before it
/// opens it. Its letters alone are looked at.
fn straight(path: &[u16]) -> Option<Vec<u16>> {
    if !is_whole(path) {
        return None;
    }
    let path = HSTRING::from_wide(path);
    let mut out = vec![0; 1 << 15];
    // SAFETY: both outlive the call.
    let long = unsafe { GetFullPathNameW(&path, Some(&mut out), None) } as usize;
    (1..out.len()).contains(&long).then(|| {
        out.truncate(long);
        out
    })
}

/// The volumes of this computer's disks that have a letter. A network drive, a folder with a letter and a drive for discs
/// are none (SM-REQ-315).
pub fn volumes() -> Result<Vec<Volume>, Lack> {
    let interfaces: Vec<(String, String)> = paths(&GUID_DEVINTERFACE_VOLUME)?
        .into_iter()
        .filter_map(|path| Some((stands_for(path.strip_prefix(r"\\?\")?)?, path)))
        .collect();
    let of = |letter: char| {
        let device = stands_for(&format!("{letter}:"))?;
        is_on_a_disk(&device).then(|| Volume {
            letter,
            path: interfaces
                .iter()
                .find(|(of, _)| *of == device)
                .map(|(_, path)| path.clone()),
            device,
        })
    };
    Ok(('A'..='Z').filter_map(of).collect())
}

/// Whether the letter is one of a volume of this computer's disks, and not of a network drive.
pub fn is_here(letter: char) -> bool {
    stands_for(&format!("{letter}:")).is_some_and(|device| is_on_a_disk(&device))
}

pub fn is_on_a_disk(device: &str) -> bool {
    let Some(name) = device.strip_prefix(r"\Device\") else {
        return false;
    };
    let parts: Vec<&str> = name.split('\\').collect();
    match parts[..] {
        [volume] => volume
            .strip_prefix("HarddiskVolume")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())),
        // Of a dynamic disk: its group and its name.
        ["HarddiskDmVolumes", group, volume] => !group.is_empty() && !volume.is_empty(),
        _ => false,
    }
}

/// Those of `disks` the volume seems to be on, by its name alone. Without a hint it may be any.
pub fn candidates<'a>(volume: &Volume, disks: &'a [Disk]) -> Vec<&'a Disk> {
    let path = volume.path.as_deref().unwrap_or_default().to_lowercase();
    let names = |disk: &&Disk| {
        let mark = disk.mark.as_ref().map(|m| m.to_lowercase());
        let own = disk.plugged.path.to_lowercase();
        // A removable one has the disk's own name in its.
        let own = own.strip_prefix(r"\\?\");
        mark.is_some_and(|m| path.contains(&m)) || own.is_some_and(|o| path.contains(o))
    };
    let named: Vec<&Disk> = disks.iter().filter(names).collect();
    match named.is_empty() {
        true => disks.iter().collect(),
        false => named,
    }
}

pub fn cards() -> Result<Vec<Card>, Lack> {
    let of = |path: String| {
        let Some(node) = if_there(node(&path))? else {
            return Ok(None);
        };
        let Some((number, _)) = if_there(property::<1>(&node, &CARD_NUMBER))? else {
            return Ok(None);
        };
        // The same as the description of the device, which is only a pointer into a list of Windows' own: to look it up there
        // has Windows write a copy of that list into its folder when the program is elevated.
        let name = property::<64>(&node, &DEVPKEY_Device_DriverDesc);
        let units = name.map_or_else(
            |_| Vec::new(),
            |(name, size)| {
                let units = name
                    .iter()
                    .flat_map(|w| [0, 16, 32, 48].map(|by| (w >> by) as u16));
                units.take((size / 2).saturating_sub(1)).collect::<Vec<_>>()
            },
        );
        Ok(Some(Card {
            number: number[0],
            name: Outside::new(&units, SHORT),
            by: by(&node),
            plugged: Plugged {
                since: since(&node),
                path,
            },
            node,
        }))
    };
    let all = paths(&CARDS)?.into_iter().filter_map(|p| of(p).transpose());
    all.collect()
}

/// What Windows last knew of the card's power, which it does not have to be asked for.
pub fn power(card: &Card) -> Power {
    #[cfg(feature = "trial")]
    if let Some(power) = crate::trial::card_power(&card.node) {
        return power;
    }
    // `CM_POWER_DATA`: its size, and then the state; 1 is at work, 2 to 4 are asleep, deeper and deeper.
    let data = property::<7>(&card.node, &DEVPKEY_Device_PowerData);
    match data.map(|(data, _)| data[0] >> 32) {
        Ok(1) => Power::On,
        Ok(2..=4) => Power::Asleep,
        _ => Power::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_leads_to_a_device() {
        let of = |path: &str| {
            let path: Vec<u16> = path.encode_utf16().collect();
            native(&path).map(|p| String::from_utf16(&p).unwrap())
        };
        let c = stands_for("C:").unwrap();
        assert_eq!(of(r"C:\a\b.exe"), Some(format!(r"{c}\a\b.exe")));
        assert_eq!(of("c:/a/x/../b.exe"), Some(format!(r"{c}\a\b.exe")));
        let other = r"\Device\Mup\server\share\b.exe";
        assert_eq!(of(r"\\server\share\b.exe").as_deref(), Some(other));
        for none in ["", r"\\?\C:\a", r"C:\a\0b"] {
            assert_eq!(of(&none.replace(r"\0", "\0")), None, "{none}");
        }
    }

    #[test]
    fn one_that_cannot_be_asked_is_not_gone() {
        assert_eq!(if_there(Ok(1)), Ok(Some(1)));
        for gone in [CR_NO_SUCH_DEVICE_INTERFACE, CR_NO_SUCH_DEVNODE] {
            assert_eq!(if_there::<u8>(Err(gone)), Ok(None));
        }
        for why in [CR_FAILURE, CR_NO_SUCH_VALUE, CR_ACCESS_DENIED] {
            assert_eq!(if_there::<u8>(Err(why)), Err(Lack::Unknown));
        }
    }

    fn disk(path: &str, mark: Option<&str>) -> Disk {
        Disk {
            plugged: Plugged {
                path: path.to_owned(),
                since: 1,
            },
            mark: mark.map(str::to_owned),
            by: By::Now,
        }
    }

    #[test]
    fn a_device_is_the_same_by_its_own_number() {
        assert_eq!(by(r"USBSTOR\DISK&VEN_A&PROD_B\0123456789&0"), By::Itself);
        // Where nothing can be asked about it, and its number is the socket's.
        assert_eq!(by(r"USBSTOR\DISK&VEN_A&PROD_B\7&1234&0"), By::Now);
    }

    #[test]
    fn a_volume_is_on_the_disk_its_name_says_or_on_any() {
        let fixed = disk(
            r"\\?\scsi#disk&ven_a#5&1#{53f56307-b6bf-11d0-94f2-00a0c91efb8b}",
            Some("{4413db57-eed3-11f0-b9b0-806e6f6e6963}"),
        );
        let stick = disk(
            r"\\?\usbstor#disk&ven_b&prod_c#123&0#{53f56307-b6bf-11d0-94f2-00a0c91efb8b}",
            None,
        );
        let all = [fixed.clone(), stick.clone()];
        let on = |path: Option<&str>| {
            let volume = Volume {
                letter: 'D',
                device: r"\Device\HarddiskVolume9".into(),
                path: path.map(str::to_owned),
            };
            candidates(&volume, &all)
                .into_iter()
                .cloned()
                .collect::<Vec<_>>()
        };
        let path = r"\\?\STORAGE#Volume#{4413DB57-EED3-11F0-B9B0-806E6F6E6963}#0000000000100000#{53f5630d-b6bf-11d0-94f2-00a0c91efb8b}";
        assert_eq!(on(Some(path)), [fixed]);
        let path = r"\\?\STORAGE#Volume#_??_USBSTOR#Disk&Ven_B&Prod_C#123&0#{53f56307-b6bf-11d0-94f2-00a0c91efb8b}#{53f5630d-b6bf-11d0-94f2-00a0c91efb8b}";
        assert_eq!(on(Some(path)), [stick]);
        assert_eq!(on(Some(r"\\?\STORAGE#Volume#other")), all);
        assert_eq!(on(None), all);
    }

    #[test]
    fn this_computer_has_the_volume_its_windows_is_on() {
        let disks = disks().unwrap();
        assert!(!disks.is_empty());
        let volumes = volumes().unwrap();
        let system = std::env::var("SystemDrive").unwrap();
        let own = volumes.iter().find(|v| system.starts_with(v.letter));
        let own = own.expect("the volume of Windows");
        assert!(!candidates(own, &disks).is_empty());
        for card in cards().unwrap() {
            assert!(!card.name.is_empty());
            power(&card);
        }
    }

    #[test]
    fn only_a_disk_of_this_computer_is_one() {
        assert!(is_on_a_disk(r"\Device\HarddiskVolume3"));
        assert!(is_on_a_disk(
            r"\Device\HarddiskDmVolumes\PhysicalDmVolumes\Volume1"
        ));
        for other in [
            r"\Device\LanmanRedirector\;Z:0\server\share",
            r"\Device\Mup\server\share",
            r"\??\C:\folder",
            r"\Device\CdRom0",
            r"\Device\HarddiskVolume3\folder",
            r"\Device\HarddiskVolume3\",
            r"\Device\HarddiskDmVolumes\PhysicalDmVolumes\Volume1\folder",
            r"\Device\HarddiskVolumeShadowCopy1",
        ] {
            assert!(!is_on_a_disk(other));
        }
    }
}
