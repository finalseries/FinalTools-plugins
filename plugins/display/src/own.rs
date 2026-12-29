//! The brightness of a laptop's own screen. It speaks no DDC/CI; Windows sets it through the graphics driver, and lets
//! programs at it by WMI (`WmiMonitorBrightness` and `WmiMonitorBrightnessMethods`), without administrator rights.

use std::marker::PhantomData;

use windows::core::{w, BSTR, PCWSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_MULTITHREADED, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Ole::{
    SafeArrayAccessData, SafeArrayGetDim, SafeArrayGetLBound, SafeArrayGetUBound,
    SafeArrayUnaccessData,
};
use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
use windows::Win32::System::Variant::{VARIANT, VT_ARRAY, VT_BOOL, VT_BSTR, VT_UI1};
use windows::Win32::System::Wmi::{
    IWbemClassObject, IWbemLocator, IWbemServices, WbemLocator, WBEM_FLAG_CONNECT_USE_MAX_WAIT,
    WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_GENERIC_FLAG_TYPE,
};

/// How long WMI may take for the next line of an answer, in milliseconds. The other monitors wait meanwhile.
const PATIENCE: i32 = 1000;

/// The built-in screens, for one thread. WMI is not asked for anything until the first one is.
#[derive(Default)]
pub struct Own {
    wmi: Option<Wmi>,
    /// What each said last, by Windows' path of it.
    known: Vec<(String, Said)>,
}

#[derive(Clone, Debug, PartialEq)]
struct Said {
    /// What WMI calls it.
    instance: String,
    now: u8,
    /// The percentages it has. Some have ten and no others.
    levels: Vec<u8>,
}

impl Own {
    /// The brightness of the screen at `path`. `only` says that there is no other built-in one.
    pub fn read(&mut self, path: &str, only: bool) -> Option<i32> {
        self.known.retain(|(of, _)| of != path);
        let all = self.ask(|wmi| wmi.levels())?;
        let said = pick(all, path, only)?;
        let now = i32::from(said.now.min(100));
        self.known.push((path.into(), said));
        Some(now)
    }

    pub fn set(&mut self, path: &str, only: bool, percent: i32) -> bool {
        let known = |own: &Own| own.known.iter().position(|(of, _)| of == path);
        if known(self).is_none() {
            self.read(path, only);
        }
        let Some(at) = known(self) else {
            return false;
        };
        let said = &self.known[at].1;
        let to = nearest(&said.levels, said.now, percent.clamp(0, 100) as u8);
        let instance = said.instance.clone();
        let done = self.ask(|wmi| wmi.set(&instance, to)).is_some();
        if done {
            self.known[at].1.now = to;
        } else {
            self.known.remove(at);
        }
        done
    }

    /// After an error the connection is made anew: the service may have been started again.
    fn ask<T>(&mut self, question: impl Fn(&Wmi) -> windows::core::Result<T>) -> Option<T> {
        if self.wmi.is_none() {
            self.wmi = Wmi::new().ok();
        }
        let answer = question(self.wmi.as_ref()?).ok();
        if answer.is_none() {
            self.wmi = None;
        }
        answer
    }
}

/// The one at `path`. A laptop that can change between two graphics chips may know its screen by another name in WMI, so
/// when there is one here and one there, it is that.
fn pick(mut all: Vec<Said>, path: &str, only: bool) -> Option<Said> {
    let at = all.iter().position(|s| same(path, &s.instance));
    let at = at.or((only && all.len() == 1).then_some(0))?;
    Some(all.swap_remove(at))
}

/// Whether `\\?\DISPLAY#SHP14AE#4&2b&0&UID8388688#{…}` and `DISPLAY\SHP14AE\4&2b&0&UID8388688_0` are one.
fn same(path: &str, instance: &str) -> bool {
    let path = path.strip_prefix(r"\\?\").unwrap_or(path);
    let device = path.rsplit_once("#{").map_or(path, |(device, _)| device);
    let instance = instance.rsplit_once('_').map_or(instance, |(one, _)| one);
    device
        .replace('#', r"\")
        .eq_ignore_ascii_case(&instance.replace('#', r"\"))
}

/// The level beside `to`. Of two as near, the one that is not on, so that small steps get somewhere.
fn nearest(levels: &[u8], now: u8, to: u8) -> u8 {
    let far = |l: &&u8| (l.abs_diff(to), **l == now);
    levels.iter().min_by_key(far).copied().unwrap_or(to)
}

/// COM on this thread, for as long as this is there.
struct Com(PhantomData<*const ()>);

impl Com {
    fn new() -> windows::core::Result<Com> {
        // SAFETY: undone once, on the same thread, as this cannot go to another.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
        Ok(Com(PhantomData))
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: `new` was successful on this thread.
        unsafe { CoUninitialize() };
    }
}

struct Wmi {
    /// Let go before COM is.
    services: IWbemServices,
    _com: Com,
}

impl Wmi {
    fn new() -> windows::core::Result<Wmi> {
        let com = Com::new()?;
        let none = BSTR::new();
        let wait = WBEM_FLAG_CONNECT_USE_MAX_WAIT.0;
        // SAFETY: COM is there on this thread, and each string is for the call.
        let services = unsafe {
            let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
            let space = BSTR::from(r"ROOT\WMI");
            locator.ConnectServer(&space, &none, &none, &none, wait, &none, None)?
        };
        // SAFETY: the proxy is there, and what is not given is as Windows has it.
        unsafe {
            CoSetProxyBlanket(
                &services,
                RPC_C_AUTHN_WINNT,
                RPC_C_AUTHZ_NONE,
                PCWSTR::null(),
                RPC_C_AUTHN_LEVEL_CALL,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                None,
                EOAC_NONE,
            )?;
        }
        Ok(Wmi {
            services,
            _com: com,
        })
    }

    fn levels(&self) -> windows::core::Result<Vec<Said>> {
        let all = self.all("WmiMonitorBrightness")?;
        let said = all.iter().filter_map(|one| {
            // One that is known but not on.
            if flag(&value(one, w!("Active"))?) == Some(false) {
                return None;
            }
            Some(Said {
                instance: words(&value(one, w!("InstanceName"))?)?,
                now: byte(&value(one, w!("CurrentBrightness"))?)?,
                levels: value(one, w!("Level"))
                    .map(|v| bytes(&v))
                    .unwrap_or_default(),
            })
        });
        Ok(said.collect())
    }

    fn set(&self, instance: &str, to: u8) -> windows::core::Result<()> {
        let with = [
            // At once: seconds.
            (w!("Timeout"), VARIANT::from(0i32)),
            (w!("Brightness"), VARIANT::from(to)),
        ];
        let (class, method) = ("WmiMonitorBrightnessMethods", w!("WmiSetBrightness"));
        self.call(class, instance, method, &with).map(|_| ())
    }

    fn all(&self, class: &str) -> windows::core::Result<Vec<IWbemClassObject>> {
        let query = BSTR::from(format!("SELECT * FROM {class}"));
        let how = WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY;
        // SAFETY: the strings are there for the call.
        let answer = unsafe {
            self.services
                .ExecQuery(&BSTR::from("WQL"), &query, how, None)?
        };
        let mut all = Vec::new();
        loop {
            let (mut one, mut count) = ([None], 0);
            // SAFETY: there is room for one, as the list says.
            let told = unsafe { answer.Next(PATIENCE, &mut one, &mut count) };
            told.ok()?;
            match one {
                [Some(one)] => all.push(one),
                // The end, or it takes too long.
                [None] => return Ok(all),
            }
        }
    }

    /// Has `instance` of `class` do `method`, and gives what it answers.
    fn call(
        &self,
        class: &str,
        instance: &str,
        method: PCWSTR,
        with: &[(PCWSTR, VARIANT)],
    ) -> windows::core::Result<Option<IWbemClassObject>> {
        let plain = WBEM_GENERIC_FLAG_TYPE(0);
        let quoted = instance.replace('\\', r"\\").replace('"', "\\\"");
        let path = BSTR::from(format!("{class}.InstanceName=\"{quoted}\""));
        let (mut about, mut takes, mut answer) = (None, None, None);
        // SAFETY: the strings and the places for what comes back are there for each call.
        unsafe {
            let class = BSTR::from(class);
            self.services
                .GetObject(&class, plain, None, Some(&mut about), None)?;
            let about: IWbemClassObject = about.ok_or_else(windows::core::Error::empty)?;
            about.GetMethod(method, 0, &mut takes, std::ptr::null_mut())?;
            let takes: IWbemClassObject = takes.ok_or_else(windows::core::Error::empty)?;
            let given = takes.SpawnInstance(0)?;
            for (name, value) in with {
                given.Put(*name, 0, value, 0)?;
            }
            let method = BSTR::from_wide(method.as_wide());
            let to = Some(&raw mut answer);
            self.services
                .ExecMethod(&path, &method, plain, None, &given, to, None)?;
        }
        Ok(answer)
    }
}

fn value(of: &IWbemClassObject, name: PCWSTR) -> Option<VARIANT> {
    let mut value = VARIANT::default();
    // SAFETY: the name ends with a nul, and `value` is there for the call and empty.
    unsafe { of.Get(name, 0, &mut value, None, None) }.ok()?;
    Some(value)
}

fn words(value: &VARIANT) -> Option<String> {
    // SAFETY: the kind says which part of the union is filled.
    unsafe {
        let inner = &value.Anonymous.Anonymous;
        (inner.vt == VT_BSTR).then(|| String::from_utf16_lossy(&inner.Anonymous.bstrVal))
    }
}

fn flag(value: &VARIANT) -> Option<bool> {
    // SAFETY: as in `words`.
    unsafe {
        let inner = &value.Anonymous.Anonymous;
        (inner.vt == VT_BOOL).then(|| inner.Anonymous.boolVal.as_bool())
    }
}

fn byte(value: &VARIANT) -> Option<u8> {
    // SAFETY: as in `words`.
    unsafe {
        let inner = &value.Anonymous.Anonymous;
        (inner.vt == VT_UI1).then(|| inner.Anonymous.bVal)
    }
}

/// None of them when it is no list of bytes.
fn bytes(value: &VARIANT) -> Vec<u8> {
    let mut all = Vec::new();
    // SAFETY: the kind says that it is a list of bytes, which stays as it is while it is held; between its bounds each
    // place is filled.
    unsafe {
        let inner = &value.Anonymous.Anonymous;
        if inner.vt.0 != VT_ARRAY.0 | VT_UI1.0 {
            return all;
        }
        let list = inner.Anonymous.parray;
        if list.is_null() || SafeArrayGetDim(list) != 1 {
            return all;
        }
        let (Ok(from), Ok(to)) = (SafeArrayGetLBound(list, 1), SafeArrayGetUBound(list, 1)) else {
            return all;
        };
        let count = usize::try_from(i64::from(to) - i64::from(from) + 1).unwrap_or(0);
        let mut at = std::ptr::null_mut();
        if count > 0 && SafeArrayAccessData(list, &mut at).is_ok() {
            if !at.is_null() {
                all.extend_from_slice(std::slice::from_raw_parts(at.cast::<u8>(), count));
            }
            let _ = SafeArrayUnaccessData(list);
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Wmi::{WBEM_E_INVALID_METHOD_PARAMETERS, WBEM_E_TYPE_MISMATCH};

    const PATH: &str =
        r"\\?\DISPLAY#SHP14AE#4&2b8e1f2e&0&UID8388688#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}";

    fn said(instance: &str) -> Said {
        Said {
            instance: instance.into(),
            now: 50,
            levels: vec![],
        }
    }

    #[test]
    fn a_screen_is_found_by_its_path() {
        let (own, other) = (
            said(r"DISPLAY\SHP14AE\4&2B8E1F2E&0&UID8388688_0"),
            said(r"DISPLAY\SHP14AE\4&2b8e1f2e&0&UID83886_0"),
        );
        let both = vec![other.clone(), own.clone()];
        assert_eq!(pick(both.clone(), PATH, true), Some(own));
        assert_eq!(pick(both, r"\\?\DISPLAY#X#1#{a}", true), None);
        // The only one there and the only one here.
        assert_eq!(pick(vec![other.clone()], PATH, true), Some(other.clone()));
        assert_eq!(pick(vec![other], PATH, false), None);
        assert_eq!(pick(vec![], PATH, true), None);
    }

    #[test]
    fn a_step_goes_to_a_level_there_is() {
        let tens: Vec<u8> = (0..=10).map(|l| l * 10).collect();
        assert_eq!(nearest(&tens, 50, 55), 60, "up from 50");
        assert_eq!(nearest(&tens, 60, 55), 50, "down from 60");
        assert_eq!(nearest(&tens, 50, 45), 40);
        assert_eq!(nearest(&tens, 50, 52), 50);
        assert_eq!(nearest(&tens, 0, 100), 100);
        assert_eq!(nearest(&[], 50, 33), 33);
        let all: Vec<u8> = (0..=100).collect();
        assert!(all.iter().all(|l| nearest(&all, 50, *l) == *l));
    }

    #[test]
    fn what_is_of_another_kind_is_not_read() {
        let (none, number) = (VARIANT::default(), VARIANT::from(50u8));
        assert!(bytes(&none).is_empty() && bytes(&number).is_empty());
        assert_eq!((byte(&none), byte(&number)), (None, Some(50)));
        assert!(words(&number).is_none() && flag(&number).is_none());
    }

    /// WMI's way itself, on what every monitor has: its description, which is read by a method of the same kind as the
    /// one that sets the brightness. It changes nothing.
    #[test]
    fn a_method_of_a_monitor_is_called() {
        let Ok(wmi) = Wmi::new() else {
            println!("no WMI here");
            return;
        };
        println!("{:?}", wmi.levels());
        let class = "WmiMonitorDescriptorMethods";
        let Ok(all) = wmi.all(class) else {
            println!("no monitor that WMI knows");
            return;
        };
        for one in all {
            // One that is known but not on does not answer.
            if flag(&value(&one, w!("Active")).unwrap()) == Some(false) {
                continue;
            }
            let instance = words(&value(&one, w!("InstanceName")).unwrap()).unwrap();
            let with = [(w!("BlockId"), VARIANT::from(0u8))];
            let method = w!("WmiGetMonitorRawEEdidV1Block");
            let answer = wmi.call(class, &instance, method, &with).unwrap().unwrap();
            let block = bytes(&value(&answer, w!("BlockContent")).unwrap());
            println!("{instance}: {} bytes", block.len());
            assert_eq!(block[..8], [0, 255, 255, 255, 255, 255, 255, 0]);
            assert!(byte(&value(&answer, w!("BlockType")).unwrap()).is_some());
        }
        // What it is given is of the right kinds, and it is only the screen that is not there.
        let error = wmi.set(r"DISPLAY\NONE\0_0", 50).unwrap_err();
        println!("{error:?}");
        assert_ne!(error.code().0, WBEM_E_TYPE_MISMATCH.0);
        assert_ne!(error.code().0, WBEM_E_INVALID_METHOD_PARAMETERS.0);
    }

    /// Changes the brightness of a laptop's own screen for a moment and puts it back.
    #[test]
    #[ignore = "changes the brightness of the built-in screen for a moment"]
    fn the_built_in_screen_here_takes_a_brightness() {
        let mut own = Own::default();
        let Some(before) = own.read("", true) else {
            println!("no built-in screen here");
            return;
        };
        let to = if before >= 50 {
            before - 20
        } else {
            before + 20
        };
        let took = own.set("", true, to);
        let wanted = own.known.first().map(|(_, s)| i32::from(s.now));
        std::thread::sleep(std::time::Duration::from_millis(800));
        let there = own.read("", true);
        assert!(own.set("", true, before));
        println!("{before} -> {to}: {took}, {there:?}");
        assert!(took && there == wanted);
    }
}
