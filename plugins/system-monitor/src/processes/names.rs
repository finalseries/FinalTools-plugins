//! The names that are not to be copied (SM-REQ-636): this computer's, and those of the accounts on it. Nobody but this
//! computer is asked, so of an account of another one only what is here is known.
#![allow(unsafe_code)]

use windows::core::{w, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::NetManagement::{
    NetApiBufferFree, NetUserEnum, FILTER_NORMAL_ACCOUNT, USER_INFO_20,
};
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::{
    ComputerNamePhysicalDnsFullyQualified, ComputerNamePhysicalDnsHostname,
    ComputerNamePhysicalNetBIOS, GetComputerNameExW,
};
use windows::Win32::System::WindowsProgramming::GetUserNameW;

use super::copy::Names;

/// Where Windows notes the accounts that have signed in, and their folders.
const PROFILES: PCWSTR = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList");
/// Accounts of people: of this computer or a domain, and of the cloud. The others are Windows' own.
const PEOPLE: [&str; 2] = ["S-1-5-21-", "S-1-12-1-"];
/// The last part of the numbers of accounts that are there from the beginning is less.
const FIRST: u32 = 1000;

/// None when not even the names of this computer and this account can be had: then nothing may be copied.
pub fn read() -> Option<Names> {
    let mut names = Names {
        computers: computers()?,
        accounts: vec![own_account()?],
        own_folder: std::env::var("USERPROFILE").ok(),
        folders: Vec::new(),
    };
    names.accounts.extend(accounts());
    for (sid, folder) in profiles() {
        let is_built_in = sid.rsplit('-').next().and_then(|n| n.parse().ok()) < Some(FIRST);
        if !PEOPLE.iter().any(|p| sid.starts_with(p)) {
            continue;
        }
        // The folder has the name the account had when it first signed in.
        let name = folder.rsplit('\\').next().unwrap_or_default();
        if !is_built_in || sid.starts_with(PEOPLE[1]) {
            names.accounts.push(name.to_owned());
        }
        let is_own = |own: &String| own.eq_ignore_ascii_case(&folder);
        if !names.own_folder.as_ref().is_some_and(is_own) {
            names.folders.push(folder);
        }
    }
    names.accounts.retain(|n| !is_windows_own(n));
    names.accounts.sort();
    names.accounts.dedup();
    Some(names)
}

/// The names that are not anybody's, whoever runs this.
fn is_windows_own(name: &str) -> bool {
    const OWN: [&str; 7] = [
        "Administrator",
        "Guest",
        "DefaultAccount",
        "WDAGUtilityAccount",
        "SYSTEM",
        "LocalService",
        "NetworkService",
    ];
    name.is_empty() || OWN.iter().any(|o| o.eq_ignore_ascii_case(name))
}

fn computers() -> Option<Vec<String>> {
    let kinds = [
        ComputerNamePhysicalNetBIOS,
        ComputerNamePhysicalDnsHostname,
        ComputerNamePhysicalDnsFullyQualified,
    ];
    let name = |kind| {
        let mut name = [0_u16; 1024];
        let mut long = name.len() as u32;
        // SAFETY: the buffer is as long as said and outlives the call.
        unsafe { GetComputerNameExW(kind, Some(PWSTR(name.as_mut_ptr())), &mut long).ok()? };
        let name = String::from_utf16_lossy(&name[..long as usize]);
        (!name.is_empty()).then_some(name)
    };
    let mut names: Vec<String> = kinds.into_iter().filter_map(name).collect();
    names.sort();
    names.dedup();
    (!names.is_empty()).then_some(names)
}

fn own_account() -> Option<String> {
    let mut name = [0_u16; 257];
    let mut long = name.len() as u32;
    // SAFETY: as above. The length is with the 0 at the end.
    unsafe { GetUserNameW(Some(PWSTR(name.as_mut_ptr())), &mut long).ok()? };
    Some(String::from_utf16_lossy(
        &name[..(long as usize).checked_sub(1)?],
    ))
}

/// The accounts of this computer. None where Windows does not tell this account.
fn accounts() -> Vec<String> {
    let mut all = Vec::new();
    let mut resume = 0;
    loop {
        let (mut buffer, mut count, mut total) = (std::ptr::null_mut(), 0, 0);
        // SAFETY: what Windows gives is as many structures as it says, read before it is freed, once.
        let asked = unsafe {
            let asked = NetUserEnum(
                PCWSTR::null(),
                20,
                FILTER_NORMAL_ACCOUNT,
                &mut buffer,
                u32::MAX,
                &mut count,
                &mut total,
                Some(&mut resume),
            );
            if !buffer.is_null() {
                let users =
                    std::slice::from_raw_parts(buffer.cast::<USER_INFO_20>(), count as usize);
                let people = users.iter().filter(|u| u.usri20_user_id >= FIRST);
                all.extend(people.filter_map(|u| u.usri20_name.to_string().ok()));
                NetApiBufferFree(Some(buffer.cast()));
            }
            asked
        };
        if asked != ERROR_MORE_DATA.0 {
            return all;
        }
    }
}

/// The number of each account that has a folder, and the folder.
fn profiles() -> Vec<(String, String)> {
    let mut all = Vec::new();
    let mut key = HKEY::default();
    // SAFETY: the key is closed once; the buffers are as long as said and outlive the calls.
    unsafe {
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, PROFILES, None, KEY_READ, &mut key) != ERROR_SUCCESS {
            return all;
        }
        for n in 0.. {
            let mut sid = [0_u16; 256];
            let mut long = sid.len() as u32;
            let name = Some(PWSTR(sid.as_mut_ptr()));
            if RegEnumKeyExW(key, n, name, &mut long, None, None, None, None) != ERROR_SUCCESS {
                break;
            }
            let sid = String::from_utf16_lossy(&sid[..long as usize]);
            let mut folder = [0_u16; 1024];
            let mut size = size_of_val(&folder) as u32;
            let asked = RegGetValueW(
                key,
                &HSTRING::from(&sid),
                w!("ProfileImagePath"),
                RRF_RT_REG_SZ,
                None,
                Some(folder.as_mut_ptr().cast()),
                Some(&mut size),
            );
            if asked == ERROR_SUCCESS {
                let long = (size as usize / 2).saturating_sub(1);
                all.push((sid, String::from_utf16_lossy(&folder[..long])));
            }
        }
        let _ = RegCloseKey(key);
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nothing of it is said here: these are the names of whoever runs this.
    #[test]
    fn this_computer_and_this_account_are_known() {
        let names = read().expect("names");
        let own = std::env::var("USERNAME").unwrap();
        let computer = std::env::var("COMPUTERNAME").unwrap();
        let has = |all: &[String], name: &str| all.iter().any(|n| n.eq_ignore_ascii_case(name));
        assert!(has(&names.computers, &computer));
        assert!(has(&names.accounts, &own) || is_windows_own(&own));
        assert!(names.own_folder.is_some());
        assert!(!has(&names.accounts, "Administrator") && !has(&names.accounts, ""));
    }
}
