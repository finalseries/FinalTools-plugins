use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::CRYPT_INTEGER_BLOB;

pub(super) fn crypt(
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
