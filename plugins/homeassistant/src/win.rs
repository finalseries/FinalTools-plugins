//! What is asked of Windows itself: whom to trust, a file that only this Windows account can read, the person's browser,
//! and which Home Assistants are in the local network.

use std::ffi::c_void;
use std::mem::size_of;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use windows::core::{w, HSTRING, PCWSTR, PSTR, PWSTR};
use windows::Win32::Foundation::{
    LocalFree, DNS_REQUEST_PENDING, ERROR_SUCCESS, FILETIME, HLOCAL, SYSTEMTIME,
};
use windows::Win32::NetworkManagement::Dns::*;
use windows::Win32::Security::Cryptography::*;
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_RETURN};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Whether Windows takes `certificate` for the one of the server `name`. `between` are the others the server sent.
pub fn trusts(certificate: &[u8], between: &[&[u8]], name: &str) -> bool {
    // SAFETY: every pointer is to something that outlives the call it is given to. The store, the certificate and the chain
    // are checked before they are used, and let go once, by their owners below.
    unsafe {
        let store = CertOpenStore(
            CERT_STORE_PROV_MEMORY,
            CERT_QUERY_ENCODING_TYPE(0),
            None,
            CERT_OPEN_STORE_FLAGS(0),
            None,
        );
        let Ok(store) = store else { return false };
        let store = Store(store);
        for one in between {
            // One that is no certificate is missed in the chain, if it is needed at all.
            let _ = CertAddEncodedCertificateToStore(
                Some(store.0),
                X509_ASN_ENCODING,
                one,
                CERT_STORE_ADD_ALWAYS,
                None,
            );
        }
        let own = Certificate(CertCreateCertificateContext(X509_ASN_ENCODING, certificate));
        if own.0.is_null() {
            return false;
        }
        let mut server = PSTR(szOID_PKIX_KP_SERVER_AUTH.0.cast_mut());
        let mut wanted = CERT_CHAIN_PARA {
            cbSize: size_of::<CERT_CHAIN_PARA>() as u32,
            ..Default::default()
        };
        wanted.RequestedUsage.dwType = USAGE_MATCH_TYPE_AND;
        wanted.RequestedUsage.Usage.cUsageIdentifier = 1;
        wanted.RequestedUsage.Usage.rgpszUsageIdentifier = &mut server;
        let mut chain = std::ptr::null_mut();
        let found = CertGetCertificateChain(
            None,
            own.0,
            None,
            Some(store.0),
            &wanted,
            0,
            None,
            &mut chain,
        );
        if found.is_err() || chain.is_null() {
            return false;
        }
        let chain = Chain(chain);
        let mut name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let mut https = HTTPSPolicyCallbackData {
            dwAuthType: AUTHTYPE_SERVER,
            pwszServerName: PWSTR(name.as_mut_ptr()),
            ..Default::default()
        };
        https.Anonymous.cbSize = size_of::<HTTPSPolicyCallbackData>() as u32;
        let policy = CERT_CHAIN_POLICY_PARA {
            cbSize: size_of::<CERT_CHAIN_POLICY_PARA>() as u32,
            pvExtraPolicyPara: (&raw mut https).cast(),
            ..Default::default()
        };
        let mut status = CERT_CHAIN_POLICY_STATUS {
            cbSize: size_of::<CERT_CHAIN_POLICY_STATUS>() as u32,
            ..Default::default()
        };
        let judged =
            CertVerifyCertificateChainPolicy(CERT_CHAIN_POLICY_SSL, chain.0, &policy, &mut status);
        judged.as_bool() && status.dwError == 0
    }
}

struct Store(HCERTSTORE);

impl Drop for Store {
    fn drop(&mut self) {
        // SAFETY: it is open, and nothing uses it any more.
        let _ = unsafe { CertCloseStore(Some(self.0), 0) };
    }
}

struct Certificate(*mut CERT_CONTEXT);

impl Drop for Certificate {
    fn drop(&mut self) {
        // SAFETY: it is null, which is allowed, or valid and used by nothing any more.
        let _ = unsafe { CertFreeCertificateContext(Some(self.0)) };
    }
}

struct Chain(*mut CERT_CHAIN_CONTEXT);

impl Drop for Chain {
    fn drop(&mut self) {
        // SAFETY: it is valid, and nothing uses it any more.
        unsafe { CertFreeCertificateChain(self.0) };
    }
}

/// Encrypts for this Windows account.
pub fn seal(open: &[u8]) -> Option<Vec<u8>> {
    // SAFETY: the two pointers are to blobs that live as long as the call.
    crypt(open, |from, to| unsafe {
        CryptProtectData(from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, to)
    })
}

/// The reverse of [`seal`]; none when it is not from there.
pub fn unseal(sealed: &[u8]) -> Option<Vec<u8>> {
    // SAFETY: as above.
    crypt(sealed, |from, to| unsafe {
        CryptUnprotectData(from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, to)
    })
}

fn crypt(
    from: &[u8],
    call: impl Fn(&CRYPT_INTEGER_BLOB, &mut CRYPT_INTEGER_BLOB) -> windows::core::Result<()>,
) -> Option<Vec<u8>> {
    let from = CRYPT_INTEGER_BLOB {
        cbData: from.len().try_into().ok()?,
        // Only read.
        pbData: from.as_ptr().cast_mut(),
    };
    let mut to = CRYPT_INTEGER_BLOB::default();
    call(&from, &mut to).ok()?;
    if to.pbData.is_null() {
        return None;
    }
    // SAFETY: on success `to` is a block of that length, allocated for the caller, who frees it once with `LocalFree`.
    unsafe {
        let made = std::slice::from_raw_parts(to.pbData, to.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(to.pbData.cast())));
        Some(made)
    }
}

/// With each traditional character as its simplified one: a person may write one and call their rooms in the other. It has as
/// many characters as before.
pub fn simplified(text: &str) -> String {
    use windows::Win32::Globalization::{LCMapStringEx, LCMAP_SIMPLIFIED_CHINESE};
    if text.is_ascii() {
        return text.into();
    }
    let from: Vec<u16> = text.encode_utf16().collect();
    let mut to = vec![0; from.len()];
    let zh = windows::core::w!("zh-CN");
    // SAFETY: the name and both texts live through the call, which is told how long they are.
    let long = unsafe {
        let how = LCMAP_SIMPLIFIED_CHINESE;
        LCMapStringEx(
            zh,
            how,
            &from,
            Some(&mut to),
            None,
            None,
            Default::default(),
        )
    };
    let same = usize::try_from(long) == Ok(from.len());
    let new = String::from_utf16(&to).ok().filter(|_| same);
    new.unwrap_or_else(|| text.into())
}

/// A time in seconds since 1970 by the person's clock: `12-24 09:01`.
pub fn clock(at: i64) -> Option<String> {
    // Tenths of a microsecond since 1601.
    let ticks = u64::try_from(at.checked_add(11_644_473_600)?.checked_mul(10_000_000)?).ok()?;
    let time = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let (mut world, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: all three live through the calls.
    unsafe {
        FileTimeToSystemTime(&time, &mut world).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &world, &mut here).ok()?;
    }
    let SYSTEMTIME {
        wMonth: month,
        wDay: day,
        wHour: hour,
        wMinute: minute,
        ..
    } = here;
    Some(format!("{month:02}-{day:02} {hour:02}:{minute:02}"))
}

/// True inside as soon as Enter is not held down, as long as anybody still wants to know.
pub fn let_go() -> Arc<AtomicBool> {
    let up = Arc::new(AtomicBool::new(false));
    let own = up.clone();
    std::thread::spawn(move || {
        // SAFETY: takes no pointer. The sign says whether the key is down.
        while unsafe { GetAsyncKeyState(VK_RETURN.0.into()) } < 0 {
            if Arc::strong_count(&own) == 1 {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        own.store(true, Ordering::Relaxed);
    });
    up
}

/// Opens an address in the person's browser. Only what is one: Windows would open a file or a program just as well.
pub fn browse(address: &str) -> bool {
    if !address.starts_with("http://") && !address.starts_with("https://") {
        return false;
    }
    let address = HSTRING::from(address);
    // SAFETY: the strings live through the call.
    let how = unsafe { ShellExecuteW(None, w!("open"), &address, None, None, SW_SHOWNORMAL) };
    // As its documentation has it: more than 32 is good.
    how.0 as usize > 32
}

/// What is said of a Home Assistant in the local network. Its computer may have several addresses, not all of them for
/// this network.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Told {
    /// What the person calls the house.
    pub name: String,
    /// Where it says itself that it is.
    pub own: Option<String>,
    pub port: u16,
    pub ips: Vec<Ipv4Addr>,
}

const KIND: &str = "_home-assistant._tcp.local";

/// What Windows heard: the callback gets no pointer of this program, so none can be too late.
static TOLD: Mutex<Vec<Told>> = Mutex::new(Vec::new());
/// One looks at a time.
static LOOKING: Mutex<()> = Mutex::new(());

fn held<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Those that are heard in the local network within `wait`.
pub fn look(wait: Duration) -> Vec<Told> {
    let _one = held(&LOOKING);
    held(&TOLD).clear();
    let kind = HSTRING::from(KIND);
    let mut request = DNS_SERVICE_BROWSE_REQUEST {
        Version: DNS_QUERY_REQUEST_VERSION1.0,
        InterfaceIndex: 0,
        QueryName: PCWSTR(kind.as_ptr()),
        pQueryContext: std::ptr::null_mut(),
        ..Default::default()
    };
    request.Anonymous.pBrowseCallback = Some(browsed);
    // Windows may look at it for as long as the question is open.
    let cancel: &'static mut DNS_SERVICE_CANCEL = Box::leak(Box::default());
    // SAFETY: the request and the name live until the question is taken back below, and the place for that for ever.
    unsafe {
        if DnsServiceBrowse(&request, cancel) != DNS_REQUEST_PENDING {
            return Vec::new();
        }
        std::thread::sleep(wait);
        let _ = DnsServiceBrowseCancel(cancel);
    }
    std::mem::take(&mut *held(&TOLD))
}

unsafe extern "system" fn browsed(status: u32, _: *const c_void, records: *const DNS_RECORDW) {
    let mut told = Told::default();
    // SAFETY: with success Windows hands over a list of records, whose fields are those of their type, and which is freed
    // here once. A text record has as many texts as it says.
    unsafe {
        let mut at = records;
        while status == ERROR_SUCCESS.0 && !at.is_null() {
            let record = &*at;
            match DNS_TYPE(record.wType) {
                DNS_TYPE_PTR => {
                    let name = record.Data.PTR.pNameHost.to_string().unwrap_or_default();
                    if let Some(name) = name.strip_suffix(KIND) {
                        told.name = name.trim_end_matches('.').into();
                    }
                }
                DNS_TYPE_SRV => told.port = record.Data.SRV.wPort,
                // In the order in which it is on the wire.
                DNS_TYPE_A => told.ips.push(record.Data.A.IpAddress.to_ne_bytes().into()),
                DNS_TYPE_TEXT => {
                    let count = record.Data.TXT.dwStringCount as usize;
                    let texts = (&raw const record.Data.TXT.pStringArray).cast::<PWSTR>();
                    for text in (0..count).map(|i| *texts.add(i)).filter(|t| !t.is_null()) {
                        let text = text.to_string().unwrap_or_default();
                        let own = text.strip_prefix("internal_url=").map(str::to_owned);
                        told.own = told.own.or(own.filter(|o| o.starts_with("http")));
                    }
                }
                _ => {}
            }
            at = record.pNext;
        }
        if !records.is_null() {
            DnsFree(Some(records.cast()), DnsFreeRecordList);
        }
    }
    let mut all = held(&TOLD);
    if told.port != 0 && !told.name.is_empty() && !all.iter().any(|a| a.name == told.name) {
        all.push(told);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_sealed_is_this_accounts() {
        let sealed = seal(b"a key").unwrap();
        assert!(!sealed.windows(5).any(|w| w == b"a key"));
        assert_eq!(unseal(&sealed).unwrap(), b"a key");
        assert_eq!(unseal(b"a key"), None);
    }

    #[test]
    fn only_a_page_is_opened() {
        for no in ["", "calc.exe", "file:///C:/", "C:\\", "ms-settings:"] {
            assert!(!browse(no));
        }
    }

    #[test]
    fn nonsense_is_not_trusted() {
        assert!(!trusts(b"no certificate", &[], "example.com"));
    }
}
