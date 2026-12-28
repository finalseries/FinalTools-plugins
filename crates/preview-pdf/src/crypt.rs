//! Files that are locked with a password (ISO 32000-2, 7.6), all the ways that are in use. Every buffer that has a password
//! or a key in it is written over when it is done with.

use safe_read::wipe;

use crate::cng::{self, Hash};
use crate::object::{Dict, Object};

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secret(pub Vec<u8>);

impl Secret {
    /// Its length is known from the first, so nothing stays behind where it was shorter.
    pub fn join(parts: &[&[u8]]) -> Secret {
        let mut all = Secret(Vec::with_capacity(parts.iter().map(|p| p.len()).sum()));
        parts.iter().for_each(|p| all.0.extend(*p));
        all
    }

    fn cut(&self, most: usize) -> Secret {
        Secret(self.0[..self.0.len().min(most)].to_vec())
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

/// The same for Windows, in UTF-16.
#[derive(Clone)]
pub struct Wide(pub Vec<u16>);

impl Wide {
    pub fn of(text: &str) -> Wide {
        let mut wide = Vec::with_capacity(text.len());
        wide.extend(text.encode_utf16());
        Wide(wide)
    }
}

impl Drop for Wide {
    fn drop(&mut self) {
        safe_read::wipe_wide(&mut self.0);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// It is not locked.
    None,
    Rc4,
    Aes128,
    Aes256,
}

/// What it takes to open a file, as it is written in there.
pub struct Lock {
    revision: i64,
    /// In bytes, of the ways before AES-256.
    length: usize,
    o: Vec<u8>,
    u: Vec<u8>,
    oe: Vec<u8>,
    ue: Vec<u8>,
    perms: Vec<u8>,
    p: i64,
    id: Vec<u8>,
    hides_metadata: bool,
    pub streams: Method,
    pub texts: Method,
}

/// What opens it.
pub struct Key {
    file: Secret,
    /// What Windows is told, one after the other until it takes it.
    pub words: Vec<Wide>,
}

const PAD: &[u8; 32] = b"\x28\xBF\x4E\x5E\x4E\x75\x8A\x41\x64\x00\x4E\x56\xFF\xFA\x01\x08\
    \x2E\x2E\x00\xB6\xD0\x68\x3E\x80\x2F\x0C\xA9\xFE\x64\x53\x69\x7A";

/// What Windows is told in the place of the password of a file that [`Lock::again`] was written for.
const WORD: &str = "x";

impl Lock {
    /// None if it takes something else than a password, or nobody knows what.
    pub fn new(dict: &Dict, id: &[u8]) -> Option<Lock> {
        if !dict.get(b"Filter").is(b"Standard") {
            return None;
        }
        let int = |name: &[u8]| dict.get(name).int();
        let text = |name: &[u8]| dict.get(name).text().unwrap_or_default().to_vec();
        let (version, revision) = (int(b"V")?, int(b"R")?);
        let method = |which: &[u8]| -> Option<Method> {
            let name = dict.get(which).name().unwrap_or(b"Identity");
            if name == b"Identity" {
                return Some(Method::None);
            }
            let filter = dict.get(b"CF").dict()?.get(name).dict()?;
            match filter.get(b"CFM").name().unwrap_or(b"None") {
                b"None" => Some(Method::None),
                b"V2" => Some(Method::Rc4),
                b"AESV2" => Some(Method::Aes128),
                b"AESV3" => Some(Method::Aes256),
                _ => None,
            }
        };
        let (streams, texts) = match version {
            1 | 2 => (Method::Rc4, Method::Rc4),
            4 | 5 => (method(b"StmF")?, method(b"StrF")?),
            _ => return None,
        };
        let is_new = version == 5;
        let fits = |m: Method| m == Method::None || (m == Method::Aes256) == is_new;
        if !fits(streams) || !fits(texts) {
            return None;
        }
        // Some write it in bytes.
        let length = match (version, int(b"Length").unwrap_or(40)) {
            (1, _) => 5,
            (4, _) => 16,
            (_, bytes @ 5..=16) => bytes as usize,
            (_, bits @ 40..=128) => bits as usize / 8,
            (5, _) => 32,
            _ => return None,
        };
        let lock = Lock {
            revision,
            length,
            o: text(b"O"),
            u: text(b"U"),
            oe: text(b"OE"),
            ue: text(b"UE"),
            perms: text(b"Perms"),
            p: int(b"P")?,
            id: id.to_vec(),
            hides_metadata: *dict.get(b"EncryptMetadata") != Object::Bool(false),
            streams,
            texts,
        };
        let is_whole = match (is_new, revision) {
            (false, 2..=4) => lock.o.len() >= 32 && lock.u.len() >= 32,
            (true, 5 | 6) => {
                let has = |b: &Vec<u8>, n: usize| b.len() >= n;
                has(&lock.o, 48) && has(&lock.u, 48) && has(&lock.oe, 32) && has(&lock.ue, 32)
            }
            _ => false,
        };
        is_whole.then_some(lock)
    }

    /// How many bytes of a password count.
    pub fn most(&self) -> usize {
        if self.revision >= 5 {
            127
        } else {
            32
        }
    }

    /// Whether this is the user's or the owner's password.
    pub fn open(&self, typed: &str) -> Option<Key> {
        let most = self.most();
        let mut all = Vec::new();
        let raw = Secret(typed.as_bytes().to_vec());
        if self.revision >= 5 {
            all.extend(prepared(typed));
            all.push(raw);
            let key = all.iter().find_map(|p| self.new_key(&p.cut(most).0));
            let words = vec![Wide::of(WORD)];
            return key.map(|file| Key { file, words });
        }
        let latin = typed.chars().all(|c| u32::from(c) < 256);
        all.extend(latin.then(|| Secret(typed.chars().map(|c| c as u8).collect())));
        all.push(raw);
        all.extend(cng::local(typed));
        let (word, file) = all.into_iter().find_map(|p| {
            let p = p.cut(most);
            let file = self.old_key(&p.0)?;
            Some((p, file))
        })?;
        // As it was typed, or each byte as a character of its own.
        let bytes = Wide(word.0.iter().map(|b| u16::from(*b)).collect());
        let words = vec![Wide::of(typed), bytes];
        Some(Key { file, words })
    }

    fn old_key(&self, word: &[u8]) -> Option<Secret> {
        let pad = |word: &[u8]| Secret::join(&[&word[..word.len().min(32)], PAD]).cut(32);
        if let Some(key) = self.user_key(&pad(word)) {
            return Some(key);
        }
        // The user's is what the owner's opens.
        let mut key = cng::hash(Hash::Md5, &[&pad(word).0]);
        for _ in 0..if self.revision >= 3 { 50 } else { 0 } {
            key = cng::hash(Hash::Md5, &[&key.0]);
        }
        let key = key.cut(self.length);
        let mut user = Secret(self.o[..32].to_vec());
        for round in (0..if self.revision >= 3 { 20 } else { 1 }).rev() {
            let key = Secret(key.0.iter().map(|b| b ^ round).collect());
            rc4(&key.0, &mut user.0);
        }
        self.user_key(&user)
    }

    fn user_key(&self, padded: &Secret) -> Option<Secret> {
        let p = (self.p as u32).to_le_bytes();
        let shows_metadata = self.revision >= 4 && !self.hides_metadata;
        let more: &[u8] = if shows_metadata { &[255; 4] } else { &[] };
        let parts = [&padded.0, &self.o[..32], &p[..], &self.id, more];
        let mut key = cng::hash(Hash::Md5, &parts).cut(self.length);
        for _ in 0..if self.revision >= 3 { 50 } else { 0 } {
            key = cng::hash(Hash::Md5, &[&key.0]).cut(self.length);
        }
        let mut is = if self.revision == 2 {
            Secret(PAD.to_vec())
        } else {
            cng::hash(Hash::Md5, &[PAD, &self.id])
        };
        for round in 0..if self.revision >= 3 { 20 } else { 1 } {
            let key = Secret(key.0.iter().map(|b| b ^ round).collect());
            rc4(&key.0, &mut is.0);
        }
        (!is.0.is_empty() && self.u.starts_with(&is.0)).then_some(key)
    }

    fn new_key(&self, word: &[u8]) -> Option<Secret> {
        let (u, o) = (&self.u[..48], &self.o[..48]);
        let key = |is: &[u8], user: &[u8], packed: &[u8]| {
            let made = self.new_hash(word, &is[32..40], user)?;
            if made.0 != is[..32] {
                return None;
            }
            let opens = self.new_hash(word, &is[40..48], user)?;
            cng::aes(&opens.0, &[0; 16], &packed[..32], false).map(Secret)
        };
        key(u, b"", &self.ue).or_else(|| key(o, u, &self.oe))
    }

    /// Algorithm 2.B, or what was there before it.
    fn new_hash(&self, word: &[u8], salt: &[u8], user: &[u8]) -> Option<Secret> {
        if self.revision >= 6 {
            strong(word, salt, user)
        } else {
            Some(cng::hash(Hash::Sha256, &[word, salt, user]))
        }
    }

    /// What is written in the place of the lock for whoever knows only the way before the newest one: the same key and the
    /// same content, opened by a word that says nothing. None for the older ones, which everybody knows.
    pub fn again(&self, key: &Key) -> Option<Dict> {
        if self.revision < 5 {
            return None;
        }
        let word = WORD.as_bytes();
        let (check, open) = (b"checking", b"opening!");
        let of = |user: &[u8]| {
            let mut is = cng::hash(Hash::Sha256, &[word, check, user]).0.clone();
            is.extend(check);
            is.extend(open);
            let opens = cng::hash(Hash::Sha256, &[word, open, user]);
            let packed = cng::aes(&opens.0, &[0; 16], &key.file.0, true);
            Some((is, packed?))
        };
        let (u, ue) = of(b"")?;
        let (o, oe) = of(&u)?;
        let name = |n: &str| Object::Name(n.into());
        let dict =
            |all: Vec<(&str, Object)>| Dict(all.into_iter().map(|(n, o)| (n.into(), o)).collect());
        let how = |m: Method| {
            name(if m == Method::None {
                "Identity"
            } else {
                "StdCF"
            })
        };
        let filter = dict(vec![
            ("CFM", name("AESV3")),
            ("AuthEvent", name("DocOpen")),
            ("Length", Object::Int(32)),
        ]);
        Some(dict(vec![
            ("Filter", name("Standard")),
            ("V", Object::Int(5)),
            ("R", Object::Int(5)),
            ("Length", Object::Int(256)),
            ("P", Object::Int(self.p)),
            ("O", Object::Text(o)),
            ("U", Object::Text(u)),
            ("OE", Object::Text(oe)),
            ("UE", Object::Text(ue)),
            ("Perms", Object::Text(self.perms.clone())),
            ("EncryptMetadata", Object::Bool(self.hides_metadata)),
            (
                "CF",
                Object::Dict(dict(vec![("StdCF", Object::Dict(filter))])),
            ),
            ("StmF", how(self.streams)),
            ("StrF", how(self.texts)),
        ]))
    }
}

impl Key {
    fn of(&self, how: Method, number: u32, generation: u16) -> Secret {
        if how == Method::Aes256 {
            return self.file.clone();
        }
        let (n, g) = (number.to_le_bytes(), generation.to_le_bytes());
        let salt: &[u8] = if how == Method::Aes128 { b"sAlT" } else { b"" };
        let key = cng::hash(Hash::Md5, &[&self.file.0, &n[..3], &g, salt]);
        key.cut((self.file.0.len() + 5).min(16))
    }

    /// As much of it as there is: the last piece of one that was cut off is lost.
    pub fn open(&self, how: Method, number: u32, generation: u16, bytes: &mut Vec<u8>) {
        match how {
            Method::None => {}
            Method::Rc4 => rc4(&self.of(how, number, generation).0, bytes),
            _ => {
                let key = self.of(how, number, generation);
                let end = bytes.len() & !15;
                let is_whole = end == bytes.len();
                let packed = bytes.get(16..end).unwrap_or_default();
                let mut all = match bytes.get(..16) {
                    Some(iv) => cng::aes(&key.0, iv, packed, false).unwrap_or_default(),
                    None => Vec::new(),
                };
                let more = usize::from(all.last().copied().unwrap_or(0));
                if is_whole && (1..=16).contains(&more) {
                    all.truncate(all.len() - more);
                }
                *bytes = all;
            }
        }
    }

    pub fn close(&self, how: Method, number: u32, generation: u16, bytes: &mut Vec<u8>) {
        match how {
            Method::None => {}
            Method::Rc4 => rc4(&self.of(how, number, generation).0, bytes),
            _ => {
                let key = self.of(how, number, generation);
                // It is only for whoever has the key as well.
                let iv = [7; 16];
                let more = 16 - bytes.len() % 16;
                bytes.resize(bytes.len() + more, more as u8);
                let all = cng::aes(&key.0, &iv, bytes, true).unwrap_or_default();
                *bytes = [&iv[..], &all].concat();
            }
        }
    }
}

/// How many bytes of what is typed do not count, where `most` do.
pub(crate) fn over(typed: &str, most: usize) -> usize {
    let is_new = most > 32;
    let is_latin = !is_new && typed.chars().all(|c| u32::from(c) < 256);
    let length = match prepared(typed).filter(|_| is_new) {
        Some(all) => all.0.len(),
        None if is_latin => typed.chars().count(),
        None => typed.len(),
    };
    length.saturating_sub(most)
}

/// How a password is written before it is compared (RFC 4013), as far as that changes one that can be typed.
fn prepared(typed: &str) -> Option<Secret> {
    let mut kept = Secret(Vec::with_capacity(typed.len()));
    for c in typed.chars() {
        match c {
            '\u{ad}' | '\u{34f}' | '\u{1806}' | '\u{180b}'..='\u{180d}' => {}
            '\u{200b}'..='\u{200d}' | '\u{2060}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' => {}
            '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}' => kept.0.push(b' '),
            c => kept.0.extend(c.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
    cng::normal(std::str::from_utf8(&kept.0).ok()?)
}

fn strong(word: &[u8], salt: &[u8], user: &[u8]) -> Option<Secret> {
    let mut key = cng::hash(Hash::Sha256, &[word, salt, user]);
    for round in 1.. {
        let one = Secret::join(&[word, &key.0, user]);
        let mut all = Secret(Vec::with_capacity(one.0.len() * 64));
        (0..64).for_each(|_| all.0.extend(&one.0));
        let all = Secret(cng::aes(key.0.get(..16)?, &key.0[16..32], &all.0, true)?);
        let sum: u32 = all.0[..16].iter().map(|b| u32::from(*b)).sum();
        let how = [Hash::Sha256, Hash::Sha384, Hash::Sha512][sum as usize % 3];
        key = cng::hash(how, &[&all.0]);
        if round >= 64 && i32::from(*all.0.last()?) <= round - 32 {
            break;
        }
    }
    Some(key.cut(32))
}

fn rc4(key: &[u8], bytes: &mut [u8]) {
    if key.is_empty() {
        return;
    }
    let mut state: [u8; 256] = std::array::from_fn(|n| n as u8);
    let mut j = 0_u8;
    for i in 0..256 {
        j = j.wrapping_add(state[i]).wrapping_add(key[i % key.len()]);
        state.swap(i, usize::from(j));
    }
    let (mut i, mut j) = (0_u8, 0_u8);
    for b in bytes {
        i = i.wrapping_add(1);
        j = j.wrapping_add(state[usize::from(i)]);
        state.swap(usize::from(i), usize::from(j));
        let at = state[usize::from(i)].wrapping_add(state[usize::from(j)]);
        *b ^= state[usize::from(at)];
    }
    wipe(&mut state);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A lock of the newest way for these bytes.
    fn lock(word: &[u8]) -> Lock {
        let file = [9; 32];
        let of = |user: &[u8]| {
            let (check, open) = (b"checksum", b"openings");
            let made = strong(word, check, user).unwrap();
            let opens = strong(word, open, user).unwrap();
            let is = [&made.0[..], check, open].concat();
            (is, cng::aes(&opens.0, &[0; 16], &file, true).unwrap())
        };
        let (u, ue) = of(b"");
        let (o, oe) = of(&u);
        Lock {
            revision: 6,
            length: 32,
            o,
            u,
            oe,
            ue,
            perms: vec![0; 16],
            p: -4,
            id: Vec::new(),
            hides_metadata: true,
            streams: Method::Aes256,
            texts: Method::Aes256,
        }
    }

    #[test]
    fn a_long_password_counts_as_far_as_the_standard_says() {
        let long = "x".repeat(127);
        assert_eq!(lock(long.as_bytes()).most(), 127);
        assert!(lock(long.as_bytes()).open(&long).is_some());
        assert!(lock(long.as_bytes())
            .open(&(long.clone() + "more"))
            .is_some());
        assert!(lock(long.as_bytes()).open(&long[1..]).is_none());
        // Three bytes each: the last one is cut in the middle.
        let chinese = "密".repeat(50);
        let lock = lock(&chinese.as_bytes()[..127]);
        assert!(lock.open(&chinese).is_some());
        assert!(lock.open(&"密".repeat(42)).is_none());
    }

    #[test]
    fn what_does_not_count_of_a_password_is_known() {
        assert_eq!(over(&"x".repeat(127), 127), 0);
        assert_eq!(over(&"密".repeat(43), 127), 2);
        assert_eq!(over(&"\u{ff11}".repeat(127), 127), 0, "a digit is one byte");
        // Of the older kind each of these is one byte, unless there is one that has none.
        assert_eq!(over(&"\u{e9}".repeat(33), 32), 1);
        assert_eq!(over(&"密".repeat(11), 32), 1);
        assert_eq!(over("", 32), 0);
    }

    #[test]
    fn what_looks_the_same_is_the_same_password() {
        let lock = lock("caf\u{e9} 1".as_bytes());
        for typed in [
            "caf\u{e9} 1",
            "cafe\u{301}\u{a0}1",
            "caf\u{e9}\u{3000}\u{ff11}\u{ad}",
        ] {
            assert!(lock.open(typed).is_some(), "{typed}");
        }
        assert!(lock.open("cafe 1").is_none());
    }

    #[test]
    fn what_was_closed_opens_again() {
        let key = Key {
            file: Secret(vec![3; 16]),
            words: Vec::new(),
        };
        for how in [Method::None, Method::Rc4, Method::Aes128] {
            for length in [0, 1, 15, 16, 17, 1_000] {
                let was: Vec<u8> = (0..length).map(|n| n as u8).collect();
                let mut bytes = was.clone();
                key.close(how, 70_000, 2, &mut bytes);
                assert_eq!(
                    bytes == was,
                    how == Method::None || length == 0 && how == Method::Rc4
                );
                let whole = bytes.clone();
                key.open(how, 70_000, 2, &mut bytes);
                assert!(bytes == was, "{how:?} {length}");
                // What was cut off is there as far as it goes.
                if how == Method::Aes128 && length == 1_000 {
                    let mut part = whole[..500].to_vec();
                    key.open(how, 70_000, 2, &mut part);
                    assert!(part.len() == 480 && was.starts_with(&part));
                }
            }
        }
        let mut short = vec![1; 7];
        key.open(Method::Aes128, 1, 0, &mut short);
        assert!(short.is_empty());
    }
}
