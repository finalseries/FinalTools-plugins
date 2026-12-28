//! The file a process was started from, to read what it says of itself. It is not opened where that would connect to
//! another computer, wake a disk or have it downloaded (SM-REQ-334).

use std::fs::File;
use std::mem::size_of;
use std::os::windows::fs::FileExt;
use std::os::windows::io::{FromRawHandle, OwnedHandle};

use windows::core::PWSTR;
use windows::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows::Wdk::Storage::FileSystem::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::IO_STATUS_BLOCK;

use super::plug::is_on_a_disk;
use super::{lack, lack_of, Owned};
use crate::source::Lack;

/// Why a file is left alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Unread {
    Network,
    Asleep,
    SleepUnknown,
    /// Only its name is on this computer.
    NotHere,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotRead {
    Left(Unread),
    Lack(Lack),
}

/// Where a path of Windows' own kind, `\Device\…`, leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// The name of the volume's device.
    Volume(String),
    Network,
    /// A drive for discs, one that a program made up, and what else there is.
    Other,
}

/// How the paths of files of other computers begin.
const NETWORK: [&str; 5] = [
    r"\Device\Mup\",
    r"\Device\LanmanRedirector\",
    r"\Device\WebDavRedirector\",
    r"\Device\WinDfs\",
    r"\Device\RdpDr\",
];

pub fn place(path: &[u16]) -> Place {
    let path = String::from_utf16_lossy(path);
    if NETWORK.iter().any(|n| starts_with(&path, n)) {
        return Place::Network;
    }
    // Where the name of the device ends. Those of dynamic disks have two parts more.
    let ends: Vec<usize> = path.match_indices('\\').map(|(at, _)| at).collect();
    let names = [2, 4].iter().filter_map(|n| path.get(..*ends.get(*n)?));
    let mut volumes = names.filter(|name| is_on_a_disk(name));
    volumes
        .next()
        .map_or(Place::Other, |name| Place::Volume(name.to_owned()))
}

fn starts_with(path: &str, with: &str) -> bool {
    path.get(..with.len())
        .is_some_and(|p| p.eq_ignore_ascii_case(with))
}

/// The path as people write it: with the letter of the drive, or that of another computer.
pub fn readable(path: &[u16], letter: impl Fn(&str) -> Option<char>) -> Vec<u16> {
    let text = String::from_utf16_lossy(path);
    if let Some(n) = NETWORK[..2].iter().find(|n| starts_with(&text, n)) {
        // `\Device\Mup\;LanmanRedirector\;Z:0000000000012345\server\share\…`
        let rest = path[n.len()..].split(|u| *u == u16::from(b'\\'));
        let rest: Vec<_> = rest
            .skip_while(|p| p.first() == Some(&u16::from(b';')))
            .collect();
        let mut out: Vec<u16> = r"\\".encode_utf16().collect();
        out.extend(rest.join(&u16::from(b'\\')));
        return out;
    }
    let Place::Volume(device) = place(path) else {
        return path.to_vec();
    };
    match letter(&device) {
        Some(letter) => {
            let mut out: Vec<u16> = format!("{letter}:").encode_utf16().collect();
            // As many units as it has in the path, whatever its name is.
            out.extend(&path[device.encode_utf16().count()..]);
            out
        }
        None => path.to_vec(),
    }
}

/// A file that may be read. It is on a disk of this computer, and all of it is there.
pub struct Program(File);

/// `IO_REPARSE_TAG_CLOUD` and its variants: a file that a cloud's program keeps in step.
const CLOUD: u32 = 0x9000_001a;
const CLOUD_MASK: u32 = 0xffff_0fff;
/// `PHCM_EXPOSE_PLACEHOLDERS`, of ntifs.h.
const EXPOSE_PLACEHOLDERS: i8 = 2;

/// `path` is on a volume whose disk is at work, which whoever calls has made sure of.
pub fn open(path: &[u16]) -> Result<Program, NotRead> {
    // SAFETY: a call by value, for this thread alone. Otherwise Windows may show a file that is not here as if it was.
    unsafe { RtlSetThreadPlaceholderCompatibilityMode(EXPOSE_PLACEHOLDERS) };
    let there = open_to_look(path).map_err(NotRead::Lack)?;
    let mut of = FILE_ATTRIBUTE_TAG_INFO::default();
    // SAFETY: the structure is of the length said and outlives the call.
    unsafe {
        GetFileInformationByHandleEx(
            there.0,
            FileAttributeTagInfo,
            (&raw mut of).cast(),
            size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32,
        )
    }
    .map_err(|e| NotRead::Lack(lack(e.code())))?;
    let has = |flag: FILE_FLAGS_AND_ATTRIBUTES| of.FileAttributes & flag.0 != 0;
    if has(FILE_ATTRIBUTE_OFFLINE)
        || has(FILE_ATTRIBUTE_RECALL_ON_OPEN)
        || has(FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS)
    {
        return Err(NotRead::Left(Unread::NotHere));
    }
    if has(FILE_ATTRIBUTE_REPARSE_POINT) && of.ReparseTag & CLOUD_MASK != CLOUD {
        // It leads somewhere else, and nobody knows where to.
        return Err(NotRead::Lack(Lack::Unknown));
    }
    // The same file, whatever has the name by now.
    let file = open_as(&[], there.0, FILE_READ_DATA).map_err(NotRead::Lack)?;
    // SAFETY: the handle is given to `File`, which closes it, and to nobody else.
    let file = unsafe { OwnedHandle::from_raw_handle(file.0) };
    Ok(Program(File::from(file)))
}

/// Opens it only to be told of it, and only if the path leads there by itself: a link on the way could lead to another
/// computer or a disk that sleeps.
fn open_to_look(path: &[u16]) -> Result<Owned, Lack> {
    open_as(path, HANDLE::default(), FILE_READ_ATTRIBUTES).map(Owned)
}

/// `path` goes on from `root`; an empty one is that itself.
fn open_as(path: &[u16], root: HANDLE, rights: FILE_ACCESS_RIGHTS) -> Result<HANDLE, Lack> {
    let long = u16::try_from(path.len() * 2).map_err(|_| Lack::Unreasonable)?;
    let name = UNICODE_STRING {
        Length: long,
        MaximumLength: long,
        Buffer: PWSTR(path.as_ptr().cast_mut()),
    };
    let of = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: root,
        ObjectName: &name,
        Attributes: OBJ_CASE_INSENSITIVE | OBJ_DONT_REPARSE,
        ..Default::default()
    };
    let (mut file, mut said) = (HANDLE::default(), IO_STATUS_BLOCK::default());
    // SAFETY: all outlive the call, and Windows does not write to the name.
    let status = unsafe {
        NtCreateFile(
            &mut file,
            rights | SYNCHRONIZE,
            &of,
            &mut said,
            None,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            FILE_OPEN,
            FILE_NON_DIRECTORY_FILE
                | FILE_SYNCHRONOUS_IO_NONALERT
                | FILE_OPEN_REPARSE_POINT
                | FILE_OPEN_NO_RECALL,
            None,
            0,
        )
    };
    match status {
        STATUS_SUCCESS => Ok(file),
        STATUS_OBJECT_NAME_NOT_FOUND | STATUS_OBJECT_PATH_NOT_FOUND => Err(Lack::NotProvided),
        status => Err(lack_of(status)),
    }
}

impl super::super::program::Bytes for Program {
    fn read(&self, at: u64, long: usize) -> Option<Vec<u8>> {
        let mut out = vec![0; long];
        let mut done = 0;
        while done < long {
            match self.0.seek_read(&mut out[done..], at + done as u64) {
                Ok(0) | Err(_) => return None,
                Ok(more) => done += more,
            }
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::program::Bytes;
    use super::*;
    use crate::disk::tests::Temp;

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn a_path_says_where_it_leads() {
        let of = |path: &str| place(&units(path));
        let volume = Place::Volume(r"\Device\HarddiskVolume3".into());
        assert_eq!(of(r"\Device\HarddiskVolume3\a\b.exe"), volume);
        let dynamic = Place::Volume(r"\Device\HarddiskDmVolumes\Group\Volume1".into());
        let on = r"\Device\HarddiskDmVolumes\Group\Volume1";
        assert_eq!(of(&format!(r"{on}\a\b.exe")), dynamic);
        assert_eq!(of(on), Place::Other);
        assert_eq!(of(r"\Device\Mup\server\share\b.exe"), Place::Network);
        assert_eq!(of(r"\device\MUP\server\share\b.exe"), Place::Network);
        assert_eq!(of(r"\Device\CdRom0\b.exe"), Place::Other);
        assert_eq!(of(r"\Device\VBoxMiniRdr\x\b.exe"), Place::Other);
        assert_eq!(of(r"C:\b.exe"), Place::Other);
        assert_eq!(of(""), Place::Other);
    }

    #[test]
    fn a_path_is_shown_with_the_letter_of_its_drive() {
        let of = |path: &str| {
            let letter = |device: &str| (device == r"\Device\HarddiskVolume3").then_some('C');
            String::from_utf16(&readable(&units(path), letter)).unwrap()
        };
        assert_eq!(of(r"\Device\HarddiskVolume3\a\b.exe"), r"C:\a\b.exe");
        let dynamic = "\\Device\\HarddiskDmVolumes\\Gr\u{fc}n\\Volume1";
        let path = units(&format!(r"{dynamic}\a.exe"));
        let shown = readable(&path, |device| (device == dynamic).then_some('E'));
        assert_eq!(String::from_utf16(&shown).unwrap(), r"E:\a.exe");
        let other = r"\Device\HarddiskVolume30\a\b.exe";
        assert_eq!(of(other), other);
        assert_eq!(
            of(r"\Device\Mup\server\share\b.exe"),
            r"\\server\share\b.exe"
        );
        let mapped = r"\Device\Mup\;LanmanRedirector\;Z:01\server\share\b.exe";
        assert_eq!(of(mapped), r"\\server\share\b.exe");
    }

    /// The path of `file` by the name of its volume's device.
    fn native(file: &std::path::Path) -> Vec<u16> {
        let path = std::fs::canonicalize(file).unwrap();
        let path = path
            .to_str()
            .unwrap()
            .strip_prefix(r"\\?\")
            .unwrap()
            .to_owned();
        let volumes = super::super::plug::volumes().unwrap();
        let of = volumes.iter().find(|v| path.starts_with(v.letter)).unwrap();
        units(&format!("{}{}", of.device, &path[2..]))
    }

    #[test]
    fn only_what_is_all_there_is_read() {
        let temp = Temp::new();
        let file = temp.0.join("a.exe");
        std::fs::write(&file, b"0123456789").unwrap();
        let path = native(&file);
        assert_eq!(
            open(&path).unwrap_or_else(|_| panic!()).read(2, 3).unwrap(),
            b"234"
        );
        assert!(open(&path)
            .unwrap_or_else(|_| panic!())
            .read(8, 3)
            .is_none());

        // One that a cloud or an archive has.
        let name = windows::core::HSTRING::from(file.as_path());
        // SAFETY: the name outlives the call.
        unsafe { SetFileAttributesW(&name, FILE_ATTRIBUTE_OFFLINE) }.unwrap();
        assert_eq!(open(&path).err(), Some(NotRead::Left(Unread::NotHere)));

        std::fs::remove_file(&file).unwrap();
        assert_eq!(open(&path).err(), Some(NotRead::Lack(Lack::NotProvided)));
    }

    #[test]
    fn a_link_on_the_way_is_not_followed() {
        let temp = Temp::new();
        let (real, link) = (temp.0.join("real"), temp.0.join("link"));
        std::fs::create_dir(&real).unwrap();
        std::fs::write(real.join("a.exe"), b"x").unwrap();
        let mut path = native(&real.join("a.exe"));
        assert!(open(&path).is_ok());
        // What an ordinary person may make: a junction, which can lead to any disk.
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/j"])
            .args([&link, &real])
            .output()
            .unwrap();
        assert!(made.status.success());
        let end = path.len() - r"real\a.exe".len();
        path.splice(end.., units(r"link\a.exe"));
        assert!(matches!(open(&path).err(), Some(NotRead::Lack(_))));
        std::fs::remove_dir(&link).unwrap();
    }
}
