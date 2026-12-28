//! Windows' own ciphers and hashes.

use windows::Win32::Globalization::{
    NormalizationKC, NormalizeString, WideCharToMultiByte, CP_ACP, WC_NO_BEST_FIT_CHARS,
};
use windows::Win32::Security::Cryptography::*;

use crate::crypt::Secret;

#[derive(Clone, Copy)]
pub enum Hash {
    Md5,
    Sha256,
    Sha384,
    Sha512,
}

/// Empty if Windows would not, which is no hash of anything.
pub fn hash(how: Hash, parts: &[&[u8]]) -> Secret {
    let (handle, length) = match how {
        Hash::Md5 => (BCRYPT_MD5_ALG_HANDLE, 16),
        Hash::Sha256 => (BCRYPT_SHA256_ALG_HANDLE, 32),
        Hash::Sha384 => (BCRYPT_SHA384_ALG_HANDLE, 48),
        Hash::Sha512 => (BCRYPT_SHA512_ALG_HANDLE, 64),
    };
    let all = Secret::join(parts);
    let mut out = Secret(vec![0; length]);
    // SAFETY: the handles are Windows' own, and the lengths go along.
    let done = unsafe { BCryptHash(handle, None, &all.0, &mut out.0) };
    if done.is_err() {
        out.0.clear();
    }
    out
}

/// AES in CBC mode, without anything about the last block. None if that is not whole, or the key no key.
pub fn aes(key: &[u8], iv: &[u8], bytes: &[u8], encrypts: bool) -> Option<Vec<u8>> {
    if !bytes.len().is_multiple_of(16) || iv.len() != 16 || !matches!(key.len(), 16 | 32) {
        return None;
    }
    if bytes.is_empty() {
        return Some(Vec::new());
    }
    let (mut iv, mut out) = (Secret(iv.to_vec()), vec![0; bytes.len()]);
    let (mut handle, mut got) = (BCRYPT_KEY_HANDLE::default(), 0);
    // SAFETY: the key is destroyed once, after its only use, and all lengths go along.
    let done = unsafe {
        BCryptGenerateSymmetricKey(BCRYPT_AES_CBC_ALG_HANDLE, &mut handle, None, key, 0)
            .ok()
            .ok()?;
        let (iv, flags) = (Some(&mut iv.0[..]), BCRYPT_FLAGS(0));
        let done = if encrypts {
            BCryptEncrypt(
                handle,
                Some(bytes),
                None,
                iv,
                Some(&mut out),
                &mut got,
                flags,
            )
        } else {
            BCryptDecrypt(
                handle,
                Some(bytes),
                None,
                iv,
                Some(&mut out),
                &mut got,
                flags,
            )
        };
        let _ = BCryptDestroyKey(handle);
        done
    };
    (done.is_ok() && got as usize == out.len()).then_some(out)
}

/// The same characters in the one form that is compared (NFKC). None if there is none.
pub fn normal(text: &str) -> Option<Secret> {
    let wide = crate::crypt::Wide::of(text);
    if wide.0.is_empty() {
        return Some(Secret::default());
    }
    // It never becomes more than 18 times as long.
    let mut to = crate::crypt::Wide(vec![0; wide.0.len() * 18]);
    // SAFETY: the lengths go along.
    let length = unsafe { NormalizeString(NormalizationKC, &wide.0, Some(&mut to.0)) };
    let normal =
        to.0.get(..usize::try_from(length).ok().filter(|l| *l > 0)?)?;
    let mut utf8 = Secret(Vec::with_capacity(normal.len() * 3));
    for c in char::decode_utf16(normal.iter().copied()) {
        let c = c.ok()?;
        utf8.0.extend(c.encode_utf8(&mut [0; 4]).as_bytes());
    }
    Some(utf8)
}

/// As programs of this computer's language write it that know no Unicode. None if they cannot.
pub fn local(text: &str) -> Option<Secret> {
    let wide = crate::crypt::Wide::of(text);
    let mut to = Secret(vec![0; wide.0.len() * 4 + 1]);
    let mut lost = windows::core::BOOL::default();
    // SAFETY: the lengths go along, and what is written to is there.
    let length = unsafe {
        let lost: *mut _ = &mut lost;
        let how = WC_NO_BEST_FIT_CHARS;
        WideCharToMultiByte(
            CP_ACP,
            how,
            &wide.0,
            Some(&mut to.0),
            None,
            Some(lost.cast()),
        )
    };
    to.0.truncate(usize::try_from(length).ok().filter(|l| *l > 0)?);
    (!lost.as_bool()).then_some(to)
}
