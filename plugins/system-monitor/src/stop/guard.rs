//! Which processes are never ended, whoever asks and with whatever rights (SM-REQ-507 to 511, C7). It goes by what Windows
//! says of the one that is held, and never by a name.

use std::time::{Duration, Instant};

use ft_plugin_guest::core::process::ToProcess;
use ft_plugin_guest::core::wire;

use crate::facts::Facts;
use crate::metrics::sys::process::{is_place, Account, Process, Rights};
use crate::source::Lack;
use crate::system;

/// The number that the kernel always has.
pub(super) const KERNEL: u32 = 4;

/// Why one is never ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    /// Windows stops with it.
    Critical,
    /// It is the kernel's own.
    Kernel,
    /// Without it nobody is signed in, or there is no desktop.
    Session,
    /// This program.
    Own,
    /// The FinalTools that started it, and that ends it with itself.
    Host,
}

/// Who else is affected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    Own,
    /// Another person's.
    Other,
    /// Windows' own, for one of its services.
    System,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Safety {
    Free(Whose),
    Kept(Kept),
    /// It cannot be told, and then it is not ended either.
    Unsure(Lack),
}

/// What is this program's own.
pub struct Ours {
    /// None when it is not certain which FinalTools it is. They are held as long as this program runs, so that nobody
    /// else ever has their numbers.
    hosts: Option<Vec<Process>>,
    /// The other process of this program, held for the same reason.
    resident: Option<Process>,
    account: Option<Account>,
}

/// The FinalTools of that number, if it can be the one that started this program.
fn host(pid: u32) -> Option<Process> {
    let process = Process::open(pid, Rights::Look).ok()?;
    let is_first = process.created().ok()? <= system::own_process().began;
    (is_first && process.has_ended() == Ok(false)).then_some(process)
}

/// The number FinalTools says that it has, in the first thing it says. Only looked at: the SDK is to read it still, and
/// does not pass it on. None as long as not all of it is there, and in it None when it does not say one.
fn said_host(input: &[u8]) -> Option<Option<u32>> {
    let (length, rest) = input.split_first_chunk::<4>()?;
    let frame = rest.get(..u32::from_le_bytes(*length) as usize)?;
    Some(match wire::decode(frame) {
        Ok((ToProcess::Hello { host, .. }, _)) => Some(host).filter(|pid| *pid != 0),
        _ => None,
    })
}

/// The same from this program's own input. FinalTools says it at once; it is not waited for longer than this.
pub fn hear_host() -> Option<u32> {
    let until = Instant::now() + Duration::from_secs(1);
    while Instant::now() < until {
        if let Some(said) = said_host(&system::waiting_input(1 << 16)?) {
            return said;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    None
}

impl Ours {
    /// `said` is the number FinalTools gave. The one Windows says started this program, `parent`, is kept with it: mostly it
    /// is the same. `resident` started this process ([`crate::resident`]).
    pub fn new(said: Option<u32>, parent: Option<u32>, resident: Option<u32>) -> Ours {
        let own = Process::open(std::process::id(), Rights::Look).ok();
        let account = own.and_then(|own| own.token().ok()?.account().ok());
        let hosts = said.and_then(host).map(|said| {
            let parent = parent.filter(|p| said.id() != Ok(*p)).and_then(host);
            std::iter::once(said).chain(parent).collect()
        });
        Ours {
            hosts,
            resident: resident.and_then(host),
            account,
        }
    }

    /// For the program that Windows has asked about. What started it has looked that none of them is its own or FinalTools
    /// ([`Ours::look_told`]), and nobody else starts it.
    pub fn of_nobody() -> Ours {
        Ours {
            hosts: Some(Vec::new()),
            ..Ours::new(None, None, None)
        }
    }

    /// The same as [`Ours::look`] by what the service said of one that this process may not look at.
    pub fn look_told(&self, pid: u32, session: u32, of: &Facts) -> Safety {
        let is_it = |p: &Process| p.id() == Ok(pid);
        self.judge(&Said {
            is_own: pid == std::process::id() || self.resident.as_ref().is_some_and(is_it),
            pid,
            is_host: self
                .hosts
                .as_ref()
                .map(|all| all.iter().any(is_it))
                .ok_or(Lack::Unknown),
            critical: of.critical,
            has_program: of.path.as_ref().map(|path| is_place(path)).map_err(|l| *l),
            session: Ok(session),
            account: of.account.clone(),
        })
    }

    /// Whether `of` may be ended. What is certain goes before what is not.
    pub fn look(&self, of: &Process) -> Safety {
        let pid = match of.id() {
            Ok(pid) => pid,
            Err(lack) => return Safety::Unsure(lack),
        };
        let account = of.token().and_then(|t| t.account());
        let hosts = self.hosts.as_ref().map(|all| {
            let mut all = all.iter();
            all.any(|h| h.id() == Ok(pid))
        });
        let is_resident = self.resident.as_ref().is_some_and(|r| r.id() == Ok(pid));
        self.judge(&Said {
            is_own: is_resident || pid == std::process::id(),
            pid,
            is_host: hosts.ok_or(Lack::Unknown),
            critical: of.is_critical(),
            has_program: of.has_program(),
            session: of.session(),
            account,
        })
    }

    fn judge(&self, of: &Said) -> Safety {
        let is_person = of.account.as_ref().map(Account::is_of_a_person);
        let kept = if of.is_own {
            Some(Kept::Own)
        } else if of.is_host == Ok(true) {
            Some(Kept::Host)
        } else if of.pid == KERNEL || of.has_program == Ok(false) {
            Some(Kept::Kernel)
        } else if of.critical == Ok(true) {
            Some(Kept::Critical)
        } else if of.session.is_ok_and(|s| s != 0) && is_person == Ok(false) {
            Some(Kept::Session)
        } else {
            None
        };
        if let Some(kept) = kept {
            return Safety::Kept(kept);
        }
        match (of.whole(), &self.account) {
            (Err(lack), _) => Safety::Unsure(lack),
            (_, None) => Safety::Unsure(Lack::Unknown),
            (Ok(account), Some(own)) if own == account => Safety::Free(Whose::Own),
            (Ok(account), _) if account.is_of_a_person() => Safety::Free(Whose::Other),
            _ => Safety::Free(Whose::System),
        }
    }
}

/// What Windows says of one.
struct Said {
    is_own: bool,
    pid: u32,
    is_host: Result<bool, Lack>,
    critical: Result<bool, Lack>,
    has_program: Result<bool, Lack>,
    session: Result<u32, Lack>,
    account: Result<Account, Lack>,
}

impl Said {
    /// Whose it is, if all of this is known.
    fn whole(&self) -> Result<&Account, Lack> {
        self.critical?;
        self.has_program?;
        self.session?;
        self.is_host?;
        self.account.as_ref().map_err(|lack| *lack)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::sys::process::tests::account;

    const NO: Lack = Lack::Administrator;

    fn ours() -> Ours {
        Ours {
            hosts: Some(Vec::new()),
            resident: None,
            account: Some(account(5, &[21, 1, 2, 3, 1001])),
        }
    }

    fn said() -> Said {
        Said {
            is_own: false,
            pid: 8000,
            is_host: Ok(false),
            critical: Ok(false),
            has_program: Ok(true),
            session: Ok(1),
            account: Ok(account(5, &[21, 1, 2, 3, 1001])),
        }
    }

    fn judge(change: impl FnOnce(&mut Said)) -> Safety {
        let mut of = said();
        change(&mut of);
        ours().judge(&of)
    }

    #[test]
    fn each_kind_that_is_protected_is_told_by_what_windows_says() {
        assert_eq!(judge(|_| ()), Safety::Free(Whose::Own));
        let kept = |of: Safety| match of {
            Safety::Kept(why) => why,
            other => panic!("{other:?}"),
        };
        assert_eq!(kept(judge(|s| s.is_own = true)), Kept::Own);
        assert_eq!(kept(judge(|s| s.is_host = Ok(true))), Kept::Host);
        assert_eq!(kept(judge(|s| s.pid = 4)), Kept::Kernel);
        assert_eq!(kept(judge(|s| s.has_program = Ok(false))), Kept::Kernel);
        assert_eq!(kept(judge(|s| s.critical = Ok(true))), Kept::Critical);
        let system = || account(5, &[18]);
        assert_eq!(kept(judge(|s| s.account = Ok(system()))), Kept::Session);
        // The desktop is drawn for an account of its own.
        let drawer = account(5, &[90, 0, 1]);
        assert_eq!(kept(judge(|s| s.account = Ok(drawer))), Kept::Session);
        let service = judge(|s| (s.account, s.session) = (Ok(system()), Ok(0)));
        assert_eq!(service, Safety::Free(Whose::System));
        let other = account(5, &[21, 1, 2, 3, 1002]);
        assert_eq!(judge(|s| s.account = Ok(other)), Safety::Free(Whose::Other));
    }

    #[test]
    fn what_the_service_says_is_judged_by_the_same_rules() {
        let facts = |path: &str, sub: &[u32], critical| Facts {
            path: Ok(path.encode_utf16().collect()),
            account: Ok(account(5, sub)),
            integrity: Ok(0x4000),
            critical,
        };
        let look = |session, of: Facts| ours().look_told(8000, session, &of);
        let place = r"\Device\HarddiskVolume3\a.exe";
        assert_eq!(
            look(0, facts(place, &[18], Ok(false))),
            Safety::Free(Whose::System)
        );
        assert_eq!(
            look(1, facts(place, &[18], Ok(false))),
            Safety::Kept(Kept::Session)
        );
        assert_eq!(
            look(0, facts(place, &[18], Ok(true))),
            Safety::Kept(Kept::Critical)
        );
        assert_eq!(
            look(0, facts("Registry", &[18], Ok(false))),
            Safety::Kept(Kept::Kernel)
        );
        assert_eq!(look(0, facts(place, &[18], Err(NO))), Safety::Unsure(NO));
        // It is not known which FinalTools it is: then it may be this one.
        let mut nobody = ours();
        nobody.hosts = None;
        let of = facts(place, &[18], Ok(false));
        assert!(matches!(
            nobody.look_told(8000, 0, &of),
            Safety::Unsure(Lack::Unknown)
        ));
        let own = ours().look_told(std::process::id(), 1, &facts(place, &[18], Ok(false)));
        assert_eq!(own, Safety::Kept(Kept::Own));
    }

    #[test]
    fn what_cannot_be_read_is_not_ended_and_not_called_critical() {
        let unsure = Safety::Unsure(NO);
        assert_eq!(judge(|s| s.critical = Err(NO)), unsure);
        assert_eq!(judge(|s| s.has_program = Err(NO)), unsure);
        assert_eq!(judge(|s| s.session = Err(NO)), unsure);
        assert_eq!(judge(|s| s.account = Err(NO)), unsure);
        assert_eq!(judge(|s| s.is_host = Err(NO)), unsure);
        // What is certain is said all the same.
        let both = judge(|s| (s.critical, s.account) = (Ok(true), Err(NO)));
        assert_eq!(both, Safety::Kept(Kept::Critical));
        let mut nobody = ours();
        nobody.account = None;
        assert!(matches!(nobody.judge(&said()), Safety::Unsure(_)));
    }

    #[test]
    fn this_program_and_the_one_that_started_it_are_protected() {
        let parent = system::host_process().expect("cargo").id;
        let ours = Ours::new(Some(parent), None, None);
        let look = |pid| match Process::open(pid, Rights::Look) {
            Ok(process) => ours.look(&process),
            Err(_) => panic!("{pid}"),
        };
        assert_eq!(look(std::process::id()), Safety::Kept(Kept::Own));
        assert_eq!(look(parent), Safety::Kept(Kept::Host));
        // With a window in a process of its own there are two that are this program.
        let both = Ours::new(None, None, Some(parent));
        let process = Process::open(parent, Rights::Look).unwrap_or_else(|_| panic!());
        assert_eq!(both.look(&process), Safety::Kept(Kept::Own));
        // Nobody said which FinalTools it is, or one that cannot be it.
        for said in [None, Some(3), Some(std::process::id() + 1)] {
            let ours = Ours::new(said, Some(parent), None);
            if ours.hosts.is_none() {
                let own = Process::open(parent, Rights::Look).unwrap_or_else(|_| panic!());
                assert!(matches!(ours.look(&own), Safety::Unsure(_)));
            }
        }
    }

    #[test]
    fn the_number_is_read_out_of_the_first_thing_that_is_said() {
        let hello = ToProcess::Hello {
            api: 1,
            data_dir: "C:\\x".into(),
            dark: false,
            language: "zh-CN".into(),
            gauges: true,
            strip: true,
            blocks: true,
            hosted: true,
            stacks: true,
            six: true,
            moving: true,
            settings: true,
            previews: true,
            rings: true,
            switches: true,
            bar: true,
            answers: true,
            pastes: true,
            host: 4321,
            stays: None,
        };
        let framed = |message: &ToProcess| {
            let frame = wire::encode(message, &[]);
            let mut all = (frame.len() as u32).to_le_bytes().to_vec();
            all.extend(frame);
            all
        };
        let whole = framed(&hello);
        assert_eq!(said_host(&whole), Some(Some(4321)));
        let mut more = whole.clone();
        more.extend(framed(&ToProcess::Shown));
        assert_eq!(said_host(&more), Some(Some(4321)));
        assert_eq!(said_host(&whole[..whole.len() - 1]), None);
        assert_eq!(said_host(&[]), None);
        assert_eq!(said_host(&framed(&ToProcess::Shown)), Some(None));
        // A FinalTools from before it was said.
        let mut old = hello;
        if let ToProcess::Hello { host, .. } = &mut old {
            *host = 0;
        }
        assert_eq!(said_host(&framed(&old)), Some(None));
    }
}
