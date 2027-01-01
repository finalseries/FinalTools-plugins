//! Another process, opened to be looked at and for nothing else (SM-REQ-333).

use std::mem::size_of;

use windows::core::{BOOL, PWSTR};
use windows::Wdk::System::Threading::{
    NtQueryInformationProcess, ProcessCommandLineInformation, PROCESSINFOCLASS,
};
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authentication::Identity::*;
use windows::Win32::Security::*;
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::*;

use super::{lack, lack_of, list, Owned};
use crate::source::Lack;

/// All that is ever asked for of another process for these values. To end one more is asked for, once the person has
/// confirmed it, and only in [`super::end`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rights {
    /// Its facts, and whether it has ended.
    Look,
    /// What it uses of graphics cards, which Windows does not tell with less.
    Cards,
}

impl Rights {
    pub const fn mask(self) -> u32 {
        match self {
            Rights::Look => PROCESS_QUERY_LIMITED_INFORMATION.0 | PROCESS_SYNCHRONIZE.0,
            Rights::Cards => PROCESS_QUERY_INFORMATION.0,
        }
    }
}

/// `ProcessEnergyValues`: what the process has cost of the battery, as numbers of eight bytes. No header of Windows' has it;
/// that the twelfth is what it sent and received was found out by sending and receiving (docs/system-monitor-redesign.md).
const ENERGY: PROCESSINFOCLASS = PROCESSINFOCLASS(76);
const ENERGY_TRAFFIC: usize = 11;

/// While it is held Windows gives the number to no other process.
pub struct Process(Owned);

pub enum NotOpen {
    /// None has that number.
    Gone,
    Lack(Lack),
}

impl Process {
    pub fn open(pid: u32, rights: Rights) -> Result<Process, NotOpen> {
        let open = |mask| {
            #[cfg(feature = "trial")]
            crate::trial::rights(pid, mask);
            // SAFETY: a call by value; the handle is closed by `Owned`.
            unsafe { OpenProcess(PROCESS_ACCESS_RIGHTS(mask), false, pid) }
        };
        let mut opened = open(rights.mask());
        // Windows lets an administrator look at its services, and not wait for them.
        if rights == Rights::Look && opened.as_ref().is_err_and(|e| e.code() == E_ACCESSDENIED) {
            opened = open(PROCESS_QUERY_LIMITED_INFORMATION.0);
        }
        match opened {
            Ok(handle) => Ok(Process(Owned(handle))),
            Err(e) if e.code() == ERROR_INVALID_PARAMETER.to_hresult() => Err(NotOpen::Gone),
            Err(e) => Err(NotOpen::Lack(lack(e.code()))),
        }
    }

    pub fn handle(&self) -> HANDLE {
        self.0 .0
    }

    /// The number of the one that is held, whatever it was opened by.
    pub fn id(&self) -> Result<u32, Lack> {
        // SAFETY: the handle lives.
        match unsafe { GetProcessId(self.handle()) } {
            0 => Err(Lack::Unknown),
            id => Ok(id),
        }
    }

    pub fn has_ended(&self) -> Result<bool, Lack> {
        // SAFETY: the handle lives.
        match unsafe { WaitForSingleObject(self.handle(), 0) } {
            WAIT_OBJECT_0 => Ok(true),
            WAIT_TIMEOUT => Ok(false),
            _ => self.has_exited(),
        }
    }

    /// The same of one that may not be waited for. What it ended with can be the very number that stands for one that goes
    /// on, and then only the list of those that run tells the two apart. Its number is no other's while it is held.
    fn has_exited(&self) -> Result<bool, Lack> {
        let mut code = 0;
        // SAFETY: the handle lives, and the place outlives the call.
        unsafe { GetExitCodeProcess(self.handle(), &mut code) }.map_err(|e| lack(e.code()))?;
        if code != STILL_ACTIVE.0 as u32 {
            return Ok(true);
        }
        let (pid, created) = (self.id()?, self.created()?);
        let (all, _) = list::processes()?;
        match all.iter().find(|p| p.pid == pid) {
            None => Ok(true),
            Some(now) if now.created == created => Ok(now.threads == 0),
            Some(_) => Err(Lack::Unknown),
        }
    }

    /// In 100 ns since 1601.
    pub fn created(&self) -> Result<u64, Lack> {
        let mut times = [FILETIME::default(); 4];
        let [created, exited, kernel, user] = &mut times;
        // SAFETY: four places that outlive the call.
        unsafe { GetProcessTimes(self.handle(), created, exited, kernel, user) }
            .map_err(|e| lack(e.code()))?;
        match u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime) {
            0 => Err(Lack::Unknown),
            created => Ok(created),
        }
    }

    /// In bytes, both ways together, since it began.
    pub fn traffic(&self) -> Result<u64, Lack> {
        // What Windows 11 has, and what it had before.
        let mut words = [0_u64; 54];
        for long in [size_of_val(&words), 272] {
            let mut needed = 0;
            // SAFETY: the buffer is at least as long as said and outlives the call.
            let status = unsafe {
                let out = words.as_mut_ptr().cast();
                NtQueryInformationProcess(self.handle(), ENERGY, out, long as u32, &mut needed)
            };
            match status {
                STATUS_SUCCESS => return Ok(words[ENERGY_TRAFFIC]),
                STATUS_INFO_LENGTH_MISMATCH => {}
                status => return Err(lack_of(status)),
            }
        }
        Err(Lack::NotProvided)
    }

    /// Where its program is, by the name of the device: finding out the letter of the drive would ask that.
    pub fn path(&self) -> Result<Vec<u16>, Lack> {
        self.image().map_err(|e| lack(e.code()))
    }

    fn image(&self) -> windows::core::Result<Vec<u16>> {
        let mut path = vec![0; 1024];
        loop {
            let mut length = path.len() as u32;
            // SAFETY: the buffer is as long as said and outlives the call.
            let asked = unsafe {
                QueryFullProcessImageNameW(
                    self.handle(),
                    PROCESS_NAME_NATIVE,
                    PWSTR(path.as_mut_ptr()),
                    &mut length,
                )
            };
            match asked {
                Ok(()) => {
                    path.truncate(length as usize);
                    return Ok(path);
                }
                Err(e)
                    if e.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult()
                        && path.len() < 1 << 16 =>
                {
                    path = vec![0; path.len() * 8];
                }
                Err(e) => return Err(e),
            }
        }
    }

    /// Whether Windows says of any file that it is the program. Of those that are the kernel's own it says none, or has a
    /// name where others have a place: `Registry`.
    pub fn has_program(&self) -> Result<bool, Lack> {
        match self.image() {
            Ok(path) => Ok(is_place(&path)),
            Err(e) if e.code() == ERROR_GEN_FAILURE.to_hresult() => Ok(false),
            Err(e) => Err(lack(e.code())),
        }
    }

    /// The session it is in: 0 is that of the services, and nobody signs in there.
    pub fn session(&self) -> Result<u32, Lack> {
        let mut session = 0;
        // SAFETY: a place that outlives the call. The number is of the one that is held as long as it is.
        unsafe { ProcessIdToSessionId(self.id()?, &mut session) }.map_err(|e| lack(e.code()))?;
        Ok(session)
    }

    /// As it is at this moment: the process may change it (SM-EDGE-313).
    pub fn command(&self) -> Result<Vec<u16>, Lack> {
        let mut words = vec![0_u64; 512];
        loop {
            let mut needed = 0;
            // SAFETY: the buffer is as long as said and outlives the call.
            let status = unsafe {
                NtQueryInformationProcess(
                    self.handle(),
                    ProcessCommandLineInformation,
                    words.as_mut_ptr().cast(),
                    (words.len() * 8) as u32,
                    &mut needed,
                )
            };
            match status {
                STATUS_SUCCESS => break,
                STATUS_INFO_LENGTH_MISMATCH | STATUS_BUFFER_TOO_SMALL | STATUS_BUFFER_OVERFLOW
                    if words.len() < 1 << 14 =>
                {
                    words = vec![0; (needed as usize / 8 + 64).max(words.len() * 2)];
                }
                status => return Err(lack_of(status)),
            }
        }
        // A `UNICODE_STRING` and right after it its text.
        let units = usize::from(words[0] as u16) / 2;
        let text = words[2..].iter();
        let text = text.flat_map(|w| {
            [
                *w as u16,
                (w >> 16) as u16,
                (w >> 32) as u16,
                (w >> 48) as u16,
            ]
        });
        let text: Vec<u16> = text.take(units).collect();
        if text.len() < units {
            return Err(Lack::Unreasonable);
        }
        Ok(text)
    }

    /// Whether Windows stops when it ends (SM-REQ-307).
    pub fn is_critical(&self) -> Result<bool, Lack> {
        #[cfg(feature = "trial")]
        if let Some(is) = self.id().ok().and_then(crate::trial::critical) {
            return is;
        }
        let mut critical = BOOL(0);
        // SAFETY: a place that outlives the call.
        unsafe { IsProcessCritical(self.handle(), &mut critical) }.map_err(|e| lack(e.code()))?;
        Ok(critical.as_bool())
    }

    pub fn token(&self) -> Result<Token, Lack> {
        let mut token = HANDLE::default();
        // SAFETY: the handle is closed by `Owned`, once.
        unsafe { OpenProcessToken(self.handle(), TOKEN_QUERY, &mut token) }
            .map_err(|e| lack(e.code()))?;
        Ok(Token(Owned(token)))
    }
}

/// A file, and not only a name: the kernel's own have that.
pub fn is_place(path: &[u16]) -> bool {
    path.first() == Some(&u16::from(b'\\'))
}

/// Who a process acts for.
pub struct Token(Owned);

/// An account's number.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Account(Vec<u32>);

impl Token {
    fn sid(&self, class: TOKEN_INFORMATION_CLASS) -> Result<Account, Lack> {
        // The longest there is, with the pointer to it in front, on a boundary for that.
        let mut out = [0_u64; 32];
        let mut length = 0;
        // SAFETY: the buffer is as long as said and holds what the pointer at its beginning points to, for both classes
        // this is called with.
        unsafe {
            let of = out.as_mut_ptr().cast();
            GetTokenInformation(
                self.0 .0,
                class,
                Some(of),
                size_of_val(&out) as u32,
                &mut length,
            )
            .map_err(|e| lack(e.code()))?;
            Account::copy((*out.as_ptr().cast::<SID_AND_ATTRIBUTES>()).Sid)
        }
    }

    pub fn account(&self) -> Result<Account, Lack> {
        self.sid(TokenUser)
    }

    /// The last part of its integrity level's number, such as 0x2000 for an ordinary one.
    pub fn integrity(&self) -> Result<u32, Lack> {
        let label = self.sid(TokenIntegrityLevel)?;
        label.0.last().copied().ok_or(Lack::Unreasonable)
    }
}

/// The parts of an account's number that it begins with: `S-1-5-21`, of a computer's or a domain's own accounts.
const OWN_AUTHORITY: [u32; 1] = [21];

impl Account {
    /// As another process has given it. None when it is none.
    pub fn of(words: Vec<u32>) -> Option<Account> {
        let parts = (words.first()? >> 8 & 0xff) as usize;
        let own = Account(words);
        // SAFETY: there is at least as much as it says of its length.
        let is = own.0.len() == parts + 2 && unsafe { IsValidSid(own.sid()) }.as_bool();
        is.then_some(own)
    }

    pub fn words(&self) -> &[u32] {
        &self.0
    }

    /// SAFETY: `sid` is one, and lives.
    unsafe fn copy(sid: PSID) -> Result<Account, Lack> {
        // SAFETY: by the above.
        unsafe {
            if !IsValidSid(sid).as_bool() {
                return Err(Lack::Unreasonable);
            }
            let length = GetLengthSid(sid) as usize;
            let mut words = vec![0_u32; length.div_ceil(4)];
            std::ptr::copy_nonoverlapping(sid.0.cast(), words.as_mut_ptr().cast::<u8>(), length);
            Ok(Account(words))
        }
    }

    fn sid(&self) -> PSID {
        PSID(self.0.as_ptr().cast_mut().cast())
    }

    /// Those after the two words with the authority.
    fn parts(&self) -> &[u32] {
        self.0.get(2..).unwrap_or_default()
    }

    fn authority(&self) -> u8 {
        // The last byte of the six; the others are 0 for all that Windows has.
        self.0.get(1).map_or(0, |w| (w >> 24) as u8)
    }

    /// `S-1-5-18`.
    pub fn number(&self) -> String {
        let parts = self.parts().iter().map(|p| format!("-{p}"));
        format!("S-1-{}{}", self.authority(), parts.collect::<String>())
    }

    /// Whether it is somebody's: of this computer or a domain (`S-1-5-21-`), or of the cloud (`S-1-12-1-`).
    pub fn is_of_a_person(&self) -> bool {
        matches!(
            (self.authority(), self.parts()),
            (5, [21, _, ..]) | (12, [1, _, ..])
        )
    }

    /// Whether this computer knows its name by itself. That of another domain's would be asked for over the network, by
    /// Windows and because of this program (SM-SAFE-09).
    fn is_known_here(&self) -> bool {
        const NT: u8 = 5;
        const ENTRA: u8 = 12;
        match (self.authority(), self.parts()) {
            (ENTRA, _) => false,
            (NT, [first, rest @ ..]) if [*first] == OWN_AUTHORITY => {
                let own = own_domain();
                own.is_some_and(|own| rest.len() == own.len() + 1 && rest.starts_with(&own))
            }
            _ => true,
        }
    }

    /// Its name, or its number where the name is not known here.
    pub fn name(&self) -> Result<String, Lack> {
        if !self.is_known_here() {
            return Ok(self.number());
        }
        let (mut name, mut domain) = ([0_u16; 257], [0_u16; 257]);
        let (mut long, mut domain_long) = (name.len() as u32, domain.len() as u32);
        let mut kind = SID_NAME_USE::default();
        // SAFETY: the buffers are as long as said and all outlive the call.
        let asked = unsafe {
            LookupAccountSidW(
                None,
                self.sid(),
                Some(PWSTR(name.as_mut_ptr())),
                &mut long,
                Some(PWSTR(domain.as_mut_ptr())),
                &mut domain_long,
                &mut kind,
            )
        };
        match asked {
            Ok(()) => {
                let of = |text: &[u16], long: u32| String::from_utf16_lossy(&text[..long as usize]);
                let (name, domain) = (of(&name, long), of(&domain, domain_long));
                Ok(if domain.is_empty() {
                    name
                } else {
                    format!(r"{domain}\{name}")
                })
            }
            Err(e) if e.code() == ERROR_NONE_MAPPED.to_hresult() => Ok(self.number()),
            Err(e) => Err(lack(e.code())),
        }
    }
}

/// What the numbers of this computer's own accounts have between `S-1-5-21` and their last part.
fn own_domain() -> Option<Vec<u32>> {
    let attributes = LSA_OBJECT_ATTRIBUTES {
        Length: size_of::<LSA_OBJECT_ATTRIBUTES>() as u32,
        ..Default::default()
    };
    let mut policy = LSA_HANDLE::default();
    let mut out = std::ptr::null_mut();
    // SAFETY: all outlive the calls; what Windows gave is freed once, after it was copied.
    unsafe {
        let view = POLICY_VIEW_LOCAL_INFORMATION as u32;
        if LsaOpenPolicy(None, &attributes, view, &mut policy) != STATUS_SUCCESS {
            return None;
        }
        let asked = LsaQueryInformationPolicy(policy, PolicyAccountDomainInformation, &mut out);
        let own = (asked == STATUS_SUCCESS && !out.is_null()).then(|| {
            let of = &*out.cast::<POLICY_ACCOUNT_DOMAIN_INFO>();
            let own = Account::copy(of.DomainSid);
            let _ = LsaFreeMemory(Some(out));
            own
        });
        let _ = LsaClose(policy);
        let own = own?.ok()?;
        own.parts()
            .strip_prefix(&OWN_AUTHORITY)
            .map(<[u32]>::to_vec)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// The number `S-1-` with these after it.
    pub fn account(authority: u32, parts: &[u32]) -> Account {
        let mut all = vec![1 | (parts.len() as u32) << 8, authority << 24];
        all.extend(parts);
        Account(all)
    }

    fn own(rights: Rights) -> Process {
        match Process::open(std::process::id(), rights) {
            Ok(own) => own,
            Err(_) => panic!("this process"),
        }
    }

    /// The four that are allowed, by their numbers in the specification.
    #[test]
    fn no_right_is_asked_for_but_those_to_look() {
        for rights in [Rights::Look, Rights::Cards] {
            assert_eq!(rights.mask() & !(0x1000 | 0x0400 | 0x0010 | 0x0010_0000), 0);
        }
    }

    #[test]
    fn what_this_process_is_is_read() {
        let own = own(Rights::Look);
        assert_eq!(own.has_ended(), Ok(false));
        assert_eq!(own.created(), Ok(crate::system::own_process().began));
        let path = String::from_utf16(&own.path().unwrap()).unwrap();
        assert!(path.starts_with(r"\Device\"), "{path}");
        let line = String::from_utf16(&own.command().unwrap()).unwrap();
        let program = std::env::args().next().unwrap();
        assert!(line.contains(&program), "{line}");
        assert_eq!(own.is_critical(), Ok(false));
        let token = own.token().unwrap();
        assert!(token.integrity().unwrap() >= 0x1000);
        let account = token.account().unwrap();
        assert!(account.number().starts_with("S-1-"));
        assert!(!account.name().unwrap().is_empty());
    }

    #[test]
    fn a_name_alone_is_no_program() {
        let of = |path: &str| is_place(&path.encode_utf16().collect::<Vec<_>>());
        assert!(of(r"\Device\HarddiskVolume3\Windows\explorer.exe"));
        for name in ["Registry", "MemCompression", ""] {
            assert!(!of(name), "{name}");
        }
        assert_eq!(own(Rights::Look).has_program(), Ok(true));
    }

    /// 259 is what Windows says of one that goes on, and one may end with it all the same.
    #[test]
    fn whether_one_has_ended_is_known_without_waiting_for_it() {
        for code in [0, 259] {
            let mut child = std::process::Command::new("cmd")
                .args(["/c", &format!("pause & exit {code}")])
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap();
            // SAFETY: a call by value; the handle is closed by `Owned`.
            let held = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, child.id()) };
            let held = Process(Owned(held.unwrap()));
            assert_eq!(held.has_ended(), Ok(false));
            drop(child.stdin.take());
            assert_eq!(child.wait().unwrap().code(), Some(code));
            assert_eq!(held.has_ended(), Ok(true), "{code}");
        }
    }

    #[test]
    fn a_name_is_only_looked_up_where_no_other_computer_is_asked() {
        // S-1-5-18, and one of a domain and one of the cloud that are not this computer's.
        let of = account;
        let system = of(5, &[18]);
        assert_eq!(system.number(), "S-1-5-18");
        assert!(system.is_known_here());
        assert_ne!(system.name(), Ok(system.number()));
        for foreign in [of(5, &[21, 1, 2, 3, 1001]), of(12, &[1, 2, 3, 4, 5])] {
            assert!(!foreign.is_known_here());
            assert_eq!(foreign.name(), Ok(foreign.number()));
        }
        let mut ours = vec![21];
        ours.extend(own_domain().unwrap());
        ours.push(500);
        assert!(of(5, &ours).is_known_here());
    }

    #[test]
    fn where_and_whose_this_process_is_is_read() {
        let own = own(Rights::Look);
        assert_eq!(own.id(), Ok(std::process::id()));
        assert_eq!(own.has_program(), Ok(true));
        assert!(own.session().is_ok());
        let of = account;
        for person in [of(5, &[21, 1, 2, 3, 1001]), of(12, &[1, 2, 3, 4, 5])] {
            assert!(person.is_of_a_person(), "{}", person.number());
        }
        // The system, its services, the ones that draw the desktop, and what only begins like a person's.
        for other in [
            of(5, &[18]),
            of(5, &[19]),
            of(5, &[80, 1, 2, 3, 4, 5]),
            of(5, &[90, 0, 1]),
            of(5, &[96, 0, 1]),
            of(5, &[21]),
            of(12, &[2, 1]),
            of(16, &[21, 1]),
        ] {
            assert!(!other.is_of_a_person(), "{}", other.number());
        }
    }

    #[test]
    fn a_number_nobody_has_is_told_from_a_refusal() {
        assert!(matches!(Process::open(3, Rights::Look), Err(NotOpen::Gone)));
    }
}
