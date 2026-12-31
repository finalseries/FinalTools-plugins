//! Whether what is started is still the same, told without keeping what it is (SM-REQ-732).
#![allow(unsafe_code)]

use windows::Win32::Security::Cryptography::*;

use super::What;

/// A SHA-256 that is made piece by piece.
pub struct Digest(BCRYPT_HASH_HANDLE);

impl Drop for Digest {
    fn drop(&mut self) {
        // SAFETY: nothing else destroys it.
        let _ = unsafe { BCryptDestroyHash(self.0) };
    }
}

impl Digest {
    pub fn new() -> Option<Digest> {
        let mut hash = BCRYPT_HASH_HANDLE::default();
        // SAFETY: the place outlives the call, and Windows makes the room it needs itself.
        let made = unsafe { BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut hash, None, None, 0) };
        made.is_ok().then_some(Digest(hash))
    }

    pub fn add(&mut self, bytes: &[u8]) -> Option<()> {
        // SAFETY: the handle lives, and the bytes outlive the call.
        unsafe { BCryptHashData(self.0, bytes, 0) }
            .is_ok()
            .then_some(())
    }

    pub fn end(self) -> Option<[u8; 32]> {
        let mut out = [0; 32];
        // SAFETY: as above; it is as long as this kind of digest is.
        unsafe { BCryptFinishHash(self.0, &mut out, 0) }
            .is_ok()
            .then_some(out)
    }
}

/// A number nobody can guess, so that two of the same content have different seals.
pub fn salt() -> Option<[u8; 16]> {
    let mut out = [0; 16];
    // SAFETY: the place outlives the call.
    unsafe { BCryptGenRandom(None, &mut out, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }
        .is_ok()
        .then_some(out)
}

/// None when its content is not known.
pub fn seal(salt: &[u8; 16], of: &What) -> Option<[u8; 32]> {
    let mut digest = Digest::new()?;
    digest.add(salt)?;
    match of {
        What::Value(kind, bytes) => {
            digest.add(&kind.to_le_bytes())?;
            digest.add(bytes)?;
        }
        What::File(content) => digest.add(content.as_ref().ok()?)?,
        What::Unknown => return None,
    }
    digest.end()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_the_usual_digest() {
        let mut digest = Digest::new().unwrap();
        digest.add(b"a").unwrap();
        digest.add(b"bc").unwrap();
        let expected = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let hex: String = digest
            .end()
            .unwrap()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(hex, expected);
    }

    #[test]
    fn a_seal_is_of_the_type_too_and_never_twice_the_same() {
        let of = |kind, bytes: &[u8]| What::Value(kind, bytes.into());
        let (one, other) = (salt().unwrap(), salt().unwrap());
        assert_eq!(seal(&one, &of(1, b"x")), seal(&one, &of(1, b"x")));
        assert_ne!(seal(&one, &of(1, b"x")), seal(&other, &of(1, b"x")));
        assert_ne!(seal(&one, &of(1, b"x")), seal(&one, &of(2, b"x")));
        assert_eq!(seal(&one, &What::Unknown), None);
    }
}
