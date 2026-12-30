//! What packaged programs have started when the person signs in (SM-REQ-727). Which tasks there are, and what each is called
//! and starts, is in the package's own list of what it brings along. Windows has a state for each, but only once its settings
//! or a sign-in have come across it. Nothing here is written.
#![allow(unsafe_code)]

use std::collections::HashMap;

use windows::core::{w, Interface, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Data::Xml::XmlLite::{
    CreateXmlReader, IXmlReader, XmlNodeType, XmlNodeType_Element, XmlNodeType_None,
};
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, S_OK};
use windows::Win32::Storage::Packaging::Appx::{
    FindPackagesByPackageFamily, GetPackagePathByFullName, PACKAGE_FILTER_HEAD,
};
use windows::Win32::UI::Shell::{SHCreateMemStream, SHLoadIndirectString};

use super::item::{inside, may_read, of_task, Awake, Item};
use super::switch::Task;
use super::sys::{Roots, Rule, Ruled};
use super::{Key, Origin};
use crate::metrics::outside::{Outside, SHORT};
use crate::metrics::sys::{file, plug};
use crate::source::Lack;

/// The most of such a list that is read, and of tasks in it.
const MOST: u64 = 8 << 20;
const MOST_TASKS: usize = 256;

/// Where the newer way to say how a program is to be started belongs.
const NEWER: PCWSTR = w!("http://schemas.microsoft.com/appx/manifest/uap/windows10/10");

/// A task as a package has it in its list.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Declared {
    id: String,
    name: String,
    program: Option<String>,
    trust: Trust,
}

/// Which of the two kinds a task is of, for which Windows has rules of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Trust {
    Full,
    Other,
}

/// A task by the name it has in the person's language, and the whole path of what it starts.
#[derive(Clone)]
struct Named {
    id: String,
    name: Outside,
    program: Option<Vec<u16>>,
    trust: Trust,
}

/// Whatever the person has chosen, a rule of an organization goes before it. It is not known of every task of which kind it
/// is.
fn under(ruled: Ruled, trust: Option<Trust>, state: Task) -> Task {
    let rule = match trust {
        Some(Trust::Full) => ruled.full,
        Some(Trust::Other) => ruled.other,
        None if ruled.full == ruled.other => ruled.full,
        None => Rule::Unsure,
    };
    match rule {
        Rule::None => state,
        Rule::Settles => Task::Managed,
        Rule::Unsure => Task::Unsure,
    }
}

#[derive(Default)]
pub struct Reader {
    /// By the full name of the package, which another version has not.
    known: HashMap<String, Vec<Named>>,
    /// The families without a task, which most are, by what Windows has written down as their package. As long as that is the
    /// same they are not asked about, which takes a millisecond for each.
    without: HashMap<String, String>,
    reads: u32,
}

/// So many times one after the other. Then all are asked about, whatever is written down.
const TRUSTED: u32 = 20;

impl Reader {
    pub fn read(&mut self, roots: &Roots, awake: &Awake) -> Result<Vec<Item>, Lack> {
        let mut out = Vec::new();
        let mut before = std::mem::take(&mut self.known);
        let mut without = std::mem::take(&mut self.without);
        if self.reads.is_multiple_of(TRUSTED) {
            without.clear();
            // A package keeps its name when the person moves it to another disk.
            before.clear();
        }
        self.reads += 1;
        let ruled = roots.ruled();
        // Windows starts them together with those of the person, and passes them over with those (SM-REQ-730).
        let is_passed = roots.passed().user_run;
        for family in roots.families()? {
            let states = roots.tasks(&family)?;
            let family = String::from_utf16_lossy(&family);
            let written = roots.package(&family);
            if written.is_some() && without.get(&family) == written.as_ref() && states.is_empty() {
                self.without
                    .extend(written.map(|package| (family, package)));
                continue;
            }
            // Windows may still have a state of what is not there any more.
            let Some(package) = packages(&family)?.into_iter().next() else {
                continue;
            };
            let named = before.remove(&package).or_else(|| named(&package, awake));
            let key = |id: &str| {
                let key: Vec<u16> = format!("{family}!{id}").encode_utf16().collect();
                Key::new(Origin::Tasks, &key)
            };
            let Some(named) = named else {
                // Then all that is known is of which there is a state.
                out.extend(states.into_iter().map(|(id, state)| {
                    let state = under(ruled, None, state);
                    of_task(
                        key(&id),
                        Outside::of(&family, SHORT),
                        state,
                        None,
                        is_passed,
                    )
                }));
                continue;
            };
            if named.is_empty() {
                self.without
                    .extend(written.map(|package| (family.clone(), package)));
            }
            // One that is not in the list is not there, whatever state there still is. One without a state is off, also when
            // the package asks to have it on: Windows shows it as off and does not start it until the person has opened the
            // program or switched it on (docs/system-monitor-m7.md, §3).
            for of in &named {
                let known = states
                    .iter()
                    .find(|(id, _)| id.eq_ignore_ascii_case(&of.id));
                let state = known.map_or(Task::Off, |(_, state)| *state);
                out.push(of_task(
                    key(&of.id),
                    of.name.clone(),
                    under(ruled, Some(of.trust), state),
                    of.program.clone(),
                    is_passed,
                ));
            }
            self.known.insert(package, named);
        }
        Ok(out)
    }
}

/// The full names of the person's packages of that family. Not those that are only parts of another.
fn packages(family: &str) -> Result<Vec<String>, Lack> {
    let family = HSTRING::from(family);
    let (mut count, mut long) = (0, 0);
    // SAFETY: with no room there is only told how much it takes.
    let asked = unsafe {
        FindPackagesByPackageFamily(
            &family,
            PACKAGE_FILTER_HEAD,
            &mut count,
            None,
            &mut long,
            None,
            None,
        )
    };
    match asked {
        ERROR_SUCCESS => return Ok(Vec::new()),
        ERROR_INSUFFICIENT_BUFFER => {}
        _ => return Err(Lack::Unknown),
    }
    let mut names = vec![PWSTR::null(); count as usize];
    let mut text = vec![0_u16; long as usize];
    // SAFETY: both are as long as said and outlive the call; what is put into the first points into the second.
    unsafe {
        let asked = FindPackagesByPackageFamily(
            &family,
            PACKAGE_FILTER_HEAD,
            &mut count,
            Some(names.as_mut_ptr()),
            &mut long,
            Some(PWSTR(text.as_mut_ptr())),
            None,
        );
        // One that has come or gone in between is seen the next time.
        if asked != ERROR_SUCCESS {
            return Err(Lack::Unknown);
        }
        let names = names.iter().take(count as usize).filter(|n| !n.is_null());
        Ok(names.filter_map(|n| n.to_string().ok()).collect())
    }
}

fn folder(package: &str) -> Option<Vec<u16>> {
    let package = HSTRING::from(package);
    let mut path = vec![0_u16; 1 << 15];
    let mut long = path.len() as u32;
    // SAFETY: the buffer is as long as said, and all outlive the call.
    let asked =
        unsafe { GetPackagePathByFullName(&package, &mut long, Some(PWSTR(path.as_mut_ptr()))) };
    (asked == ERROR_SUCCESS).then(|| {
        path.truncate((long as usize).saturating_sub(1));
        path
    })
}

/// None when the package's list cannot be read.
fn named(package: &str, awake: &Awake) -> Option<Vec<Named>> {
    let folder = folder(package)?;
    let native = plug::native(&folder)?;
    may_read(&native, awake).ok()?;
    let list: Vec<u16> = "AppxManifest.xml".encode_utf16().collect();
    let mut bytes = Vec::new();
    let file = file::open(&inside(&native, &list)).ok()?;
    file.all(MOST, |part| {
        bytes.extend_from_slice(part);
        Some(())
    })?;
    let of = |task: Declared| Named {
        name: Outside::of(&name(package, &task.name), SHORT),
        program: task.program.map(|p| {
            let program: Vec<u16> = p.replace('/', "\\").encode_utf16().collect();
            inside(&folder, &program)
        }),
        id: task.id,
        trust: task.trust,
    };
    Some(declared(&bytes)?.into_iter().map(of).collect())
}

/// The name in the person's language, or that of the package when Windows has none.
fn name(package: &str, written: &str) -> String {
    let Some(of) = written.strip_prefix("ms-resource:") else {
        return written.to_owned();
    };
    let own = package.split('_').next().unwrap_or_default();
    let ways = match of.strip_prefix('/') {
        Some(whole) if whole.starts_with('/') => vec![written.to_owned()],
        Some(path) => vec![format!("ms-resource://{own}/{path}")],
        None => vec![
            format!("ms-resource://{own}/Resources/{of}"),
            format!("ms-resource://{own}/{of}"),
        ],
    };
    let mut names = ways.iter().filter_map(|way| {
        let mut out = vec![0; SHORT];
        // SAFETY: both outlive the call.
        let asked = unsafe {
            SHLoadIndirectString(
                &HSTRING::from(format!("@{{{package}?{way}}}")),
                &mut out,
                None,
            )
        };
        asked.ok()?;
        let end = out.iter().position(|u| *u == 0)?;
        Some(String::from_utf16_lossy(&out[..end])).filter(|n| !n.is_empty())
    });
    names.next().unwrap_or_else(|| own.to_owned())
}

/// The tasks in the list. None when it cannot be made out.
fn declared(xml: &[u8]) -> Option<Vec<Declared>> {
    // SAFETY: the reader is given what it has to say where to put it, and holds on to the stream itself. It looks for
    // nothing outside the text, as it is by itself.
    let reader = unsafe {
        let mut reader = std::ptr::null_mut();
        CreateXmlReader(&IXmlReader::IID, &mut reader, None).ok()?;
        let reader = IXmlReader::from_raw(reader);
        reader.SetInput(&SHCreateMemStream(Some(xml))?).ok()?;
        reader
    };
    let mut out = Vec::new();
    // What the program starts by itself, and what the part of the list that is read starts instead.
    let (mut own, mut instead, mut is_task) = (None, None, false);
    let (mut of_own, mut of_instead) = (None, None);
    loop {
        let mut kind = XmlNodeType::default();
        // SAFETY: the place outlives the call.
        let read = unsafe { reader.Read(Some(&mut kind)) };
        if read.is_err() {
            return None;
        }
        if read != S_OK || kind == XmlNodeType_None {
            return Some(out);
        }
        if kind != XmlNodeType_Element {
            continue;
        }
        match &*local(&reader)? {
            "Application" => {
                own = attribute(&reader, "Executable");
                of_own = trust(&reader);
                is_task = false;
            }
            "Extension" => {
                is_task = attribute(&reader, "Category").as_deref() == Some("windows.startupTask");
                instead = attribute(&reader, "Executable");
                of_instead = trust(&reader);
            }
            // Whoever has more is not said to have so many.
            "StartupTask" if is_task && out.len() == MOST_TASKS => return None,
            "StartupTask" if is_task => {
                let id = attribute(&reader, "TaskId");
                out.extend(id.map(|id| Declared {
                    name: attribute(&reader, "DisplayName").unwrap_or_else(|| id.clone()),
                    program: instead.clone().or_else(|| own.clone()),
                    trust: of_instead.or(of_own).unwrap_or(Trust::Other),
                    id,
                }));
            }
            _ => {}
        }
    }
}

/// As the program says how it is to be started, in the older way or the newer. None when it does not say.
fn trust(reader: &IXmlReader) -> Option<Trust> {
    let is_full = match attribute_in(reader, NEWER, "TrustLevel") {
        Some(level) => level == "mediumIL",
        None => {
            attribute(reader, "EntryPoint")?.eq_ignore_ascii_case("Windows.FullTrustApplication")
        }
    };
    Some(if is_full { Trust::Full } else { Trust::Other })
}

fn local(reader: &IXmlReader) -> Option<String> {
    let (mut name, mut long) = (PCWSTR::null(), 0);
    // SAFETY: the text is the reader's, as long as it says, and copied before it goes on.
    unsafe {
        reader.GetLocalName(&mut name, Some(&mut long)).ok()?;
        Some(String::from_utf16_lossy(std::slice::from_raw_parts(
            name.0,
            long as usize,
        )))
    }
}

fn attribute(reader: &IXmlReader, name: &str) -> Option<String> {
    attribute_in(reader, PCWSTR::null(), name)
}

/// The same of one with a prefix, by what that stands for.
fn attribute_in(reader: &IXmlReader, space: PCWSTR, name: &str) -> Option<String> {
    let (mut value, mut long) = (PCWSTR::null(), 0);
    // SAFETY: as above. It goes back to where it was.
    unsafe {
        if reader.MoveToAttributeByName(&HSTRING::from(name), space) != S_OK {
            return None;
        }
        let asked = reader.GetValue(&mut value, Some(&mut long));
        let out = asked
            .is_ok()
            .then(|| String::from_utf16_lossy(std::slice::from_raw_parts(value.0, long as usize)));
        let _ = reader.MoveToElement();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tasks_are_found_in_the_list_of_a_package() {
        let list = r#"<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="http://a" xmlns:desktop="http://b" xmlns:uap5="http://c" xmlns:uap10="http://schemas.microsoft.com/appx/manifest/uap/windows10/10"><Applications>
<Application Id="App" Executable="App.exe" EntryPoint="Windows.FullTrustApplication"><Extensions>
  <uap5:Extension Category="windows.startupTask">
    <uap5:StartupTask TaskId="One" Enabled="false" DisplayName="ms-resource:Name"/>
  </uap5:Extension>
  <desktop:Extension Category="windows.startupTask" Executable="in\other.exe" EntryPoint="x">
    <desktop:StartupTask TaskId="Two" DisplayName="A &amp; B"/>
  </desktop:Extension>
  <Extension Category="windows.other"><StartupTask TaskId="None"/></Extension>
</Extensions></Application>
<Application Id="New" Executable="New.exe" uap10:TrustLevel="mediumIL"><Extensions>
  <uap5:Extension Category="windows.startupTask"><uap5:StartupTask TaskId="Three"/></uap5:Extension>
</Extensions></Application></Applications></Package>"#;
        let of = |id: &str, name: &str, program: &str, trust: Trust| Declared {
            id: id.into(),
            name: name.into(),
            program: Some(program.into()),
            trust,
        };
        let expected = vec![
            of("One", "ms-resource:Name", "App.exe", Trust::Full),
            of("Two", "A & B", r"in\other.exe", Trust::Other),
            of("Three", "Three", "New.exe", Trust::Full),
        ];
        assert_eq!(declared(list.as_bytes()), Some(expected));
        assert_eq!(declared(&list.as_bytes()[..400]), None);
        assert_eq!(declared(b"no list"), None);
    }

    #[test]
    fn a_rule_goes_before_what_the_person_chose() {
        let none = Ruled::default();
        let one = Ruled {
            full: Rule::Settles,
            ..none
        };
        let both = Ruled {
            other: Rule::Settles,
            ..one
        };
        let unsure = Ruled {
            full: Rule::Unsure,
            ..none
        };
        assert_eq!(under(none, Some(Trust::Full), Task::On), Task::On);
        assert_eq!(under(none, None, Task::Off), Task::Off);
        assert_eq!(under(one, Some(Trust::Full), Task::On), Task::Managed);
        assert_eq!(under(one, Some(Trust::Other), Task::On), Task::On);
        assert_eq!(under(one, None, Task::On), Task::Unsure);
        assert_eq!(under(both, None, Task::On), Task::Managed);
        assert_eq!(under(unsure, Some(Trust::Full), Task::On), Task::Unsure);
        assert_eq!(under(unsure, Some(Trust::Other), Task::On), Task::On);
    }

    #[test]
    fn a_list_that_is_too_long_is_not_cut_off_unsaid() {
        let of = |count: usize| {
            let tasks: String = (0..count)
                .map(|n| format!(r#"<StartupTask TaskId="{n}"/>"#))
                .collect();
            let begin = r#"<Extension Category="windows.startupTask">"#;
            declared(format!("{begin}{tasks}</Extension>").as_bytes()).map(|all| all.len())
        };
        assert_eq!(of(MOST_TASKS), Some(MOST_TASKS));
        assert_eq!(of(MOST_TASKS + 1), None);
    }

    #[test]
    fn a_family_that_is_not_there_has_no_package() {
        let none = "Nobody.HasThis_8wekyb3d8bbwe";
        assert_eq!(packages(none), Ok(Vec::new()));
        assert!(folder("Nobody.HasThis_1.0.0.0_x64__8wekyb3d8bbwe").is_none());
    }
}
