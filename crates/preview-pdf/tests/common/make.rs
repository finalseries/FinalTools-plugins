//! PDF files, made for the tests: nothing in them is anybody's.

use std::io::Write;

use windows::Win32::Security::Cryptography::*;

/// How a file of the tests is locked. Another program made the four keys, so what is tested is not tested by itself.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lock {
    Rc4,
    Aes128,
    /// AES-256 by the way that was in use before the newest one, and that one.
    Old256,
    New256,
    /// The same with another password: with a space, and Chinese.
    Chinese,
}

pub const PASSWORD: &str = "aT0+b";
pub const OWNER: &str = "own";
pub const CHINESE: &str = "中 文密码";
const ID: &str = "30313233343536373839616263646566";

struct Known {
    v: u32,
    r: u32,
    key: &'static str,
    o: &'static str,
    u: &'static str,
    oe: &'static str,
    ue: &'static str,
    perms: &'static str,
}

impl Lock {
    fn known(self) -> Known {
        let old = |v, r| Known {
            v,
            r,
            key: "29a37e2d9288c508d5bb32f148cd4722",
            o: "2c1090c2421ba4b8e6059039078fcfc161bec367179c1f800bd4f9f2906fc2c7",
            u: "e7561668be4f0d9e5b7f00ceb787e7b00021446990b9e4114071a4d9104984c1",
            oe: "",
            ue: "",
            perms: "",
        };
        match self {
            Lock::Rc4 => old(2, 3),
            Lock::Aes128 => old(4, 4),
            Lock::Old256 => Known {
                v: 5,
                r: 5,
                key: "95d7feb47913e2806d71cc527c97ce12598c067041ebe98344ae8a518972f988",
                o: "0375a31978c87db29ec9a77f5e824166230a8463df6938baade442f37865f0fc\
                    5af9f82b0618293d235e52e546d3463a",
                u: "54409a8da843a486b68b24cc4a8d5bae111e30cc393f8ed2385256f9f37c1f96\
                    75b0b4dc4b7c915c2000be9474d20c37",
                oe: "2ac50cc47cd55b8a6cf6573f20a7195c246665cd2514fa473605147a322b6129",
                ue: "29acad370d14524dbd13992112a0e7f68a69d9d70a9495dcb758e6a9ddd1d337",
                perms: "b8b68a2cbcbc10ab44d72daa4e235c0e",
            },
            Lock::New256 => Known {
                v: 5,
                r: 6,
                key: "4ed646e79f5264aaa42275407c94bbc3ce785ac85170cdea59077b012a1cdc3b",
                o: "371a240a25a9a0fa46ae9877e57760123817cc2200e39a7603dd2a134093da0b\
                    d74126b6ff21fabf68104f101c1e7818",
                u: "91ae3564b439260a9c2c334e63cda30254547a2dece990184593937d52edd0c9\
                    87b798bc110c81c305e4edc911e8964b",
                oe: "0f7cd1846bc2129add276273d8a18eaa005ba339bc9c5f227756094fca8b86a5",
                ue: "b4cc67f5dafdbba44fa096e0d0b0022424717afb3909e75f49d60daa1034aada",
                perms: "e8a0e210ea9763a98e203c8a739b6023",
            },
            Lock::Chinese => Known {
                v: 5,
                r: 6,
                key: "1432d61836df423540e632b4b6f02defdb3ac9956b0237f14c24cccf1d26963e",
                o: "43aa855d79aa38cbbdff14541fed858abda035cf395972aa38c84358f6cbfb67\
                    73eb95793fca1be1debca297edff78d6",
                u: "688c45ee613a876b25ded7f70b30287951650b450575453bcad9a5a6c6ea7084\
                    bce180b00762f2a725bb506eaf00a263",
                oe: "7473451f67b5cc10e4f9ff9bedd095bbdde46f3b1701cf91656d20a289a03783",
                ue: "3750a68f3faf00366aec82bff38539fd1bd038b7be168ec3a5a3680a901c3ad3",
                perms: "5a09eb89bb8c3eddbb1a7a16888e0903",
            },
        }
    }

    fn dict(self) -> String {
        let k = self.known();
        let filter = |method: &str, length: u32| {
            format!(
                "/CF <</StdCF <</CFM /{method} /AuthEvent /DocOpen /Length {length}>>>> \
                 /StmF /StdCF /StrF /StdCF"
            )
        };
        let more = match self {
            Lock::Rc4 => String::new(),
            Lock::Aes128 => filter("AESV2", 16),
            _ => format!(
                "/OE <{}> /UE <{}> /Perms <{}> {}",
                k.oe,
                k.ue,
                k.perms,
                filter("AESV3", 32)
            ),
        };
        format!(
            "<</Filter /Standard /V {} /R {} /Length {} /P -1028 /O <{}> /U <{}> {more}>>",
            k.v,
            k.r,
            k.key.len() * 4,
            k.o,
            k.u
        )
    }

    fn close(self, number: u32, bytes: &[u8]) -> Vec<u8> {
        let mut key = hex(self.known().key);
        if key.len() == 16 {
            key.extend(&number.to_le_bytes()[..3]);
            key.extend([0; 2]);
            if self == Lock::Aes128 {
                key.extend(b"sAlT");
            }
            key = md5(&key);
        }
        if self == Lock::Rc4 {
            return rc4(&key, bytes);
        }
        let iv = [73; 16];
        let more = 16 - bytes.len() % 16;
        let mut whole = bytes.to_vec();
        whole.resize(bytes.len() + more, more as u8);
        [&iv[..], &aes(&key, iv, &whole)].concat()
    }
}

pub fn hex(text: &str) -> Vec<u8> {
    let pairs = text.as_bytes().as_chunks::<2>().0.iter();
    let of = |p: &[u8; 2]| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap();
    pairs.map(of).collect()
}

fn md5(bytes: &[u8]) -> Vec<u8> {
    let mut to = vec![0; 16];
    // SAFETY: the lengths go along.
    unsafe { BCryptHash(BCRYPT_MD5_ALG_HANDLE, None, bytes, &mut to) }.unwrap();
    to
}

fn aes(key: &[u8], mut iv: [u8; 16], bytes: &[u8]) -> Vec<u8> {
    let (mut to, mut got) = (vec![0; bytes.len()], 0);
    let mut handle = BCRYPT_KEY_HANDLE::default();
    let how = BCRYPT_FLAGS(0);
    // SAFETY: the lengths go along, and the key is destroyed once.
    unsafe {
        BCryptGenerateSymmetricKey(BCRYPT_AES_CBC_ALG_HANDLE, &mut handle, None, key, 0).unwrap();
        BCryptEncrypt(
            handle,
            Some(bytes),
            None,
            Some(&mut iv),
            Some(&mut to),
            &mut got,
            how,
        )
        .unwrap();
        BCryptDestroyKey(handle).unwrap();
    }
    to
}

fn rc4(key: &[u8], bytes: &[u8]) -> Vec<u8> {
    let mut s: Vec<u8> = (0..=255).collect();
    let mut j = 0_usize;
    for i in 0..256 {
        j = (j + usize::from(s[i]) + usize::from(key[i % key.len()])) % 256;
        s.swap(i, j);
    }
    let (mut i, mut j) = (0_usize, 0_usize);
    let mut next = |b: &u8| {
        i = (i + 1) % 256;
        j = (j + usize::from(s[i])) % 256;
        s.swap(i, j);
        b ^ s[(usize::from(s[i]) + usize::from(s[j])) % 256]
    };
    bytes.iter().map(&mut next).collect()
}

pub fn pack(bytes: &[u8]) -> Vec<u8> {
    let mut to = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    to.write_all(bytes).unwrap();
    to.finish().unwrap()
}

/// The objects of a file, by their numbers from 1 on.
#[derive(Default)]
pub struct Doc {
    pub objects: Vec<Vec<u8>>,
    pub lock: Option<Lock>,
    /// The objects are in streams of so many, and the table is one too.
    pub packed: Option<usize>,
    /// In the trailer besides.
    pub trailer: String,
}

impl Doc {
    pub fn new() -> Doc {
        Doc::default()
    }

    pub fn add(&mut self, body: impl AsRef<[u8]>) -> u32 {
        self.objects.push(body.as_ref().to_vec());
        self.objects.len() as u32
    }

    pub fn set(&mut self, number: u32, body: impl AsRef<[u8]>) {
        self.objects[number as usize - 1] = body.as_ref().to_vec();
    }

    /// A text as it is written in the object with this number.
    pub fn text(&self, number: u32, text: &str) -> String {
        let bytes = match self.lock {
            Some(lock) => lock.close(number, text.as_bytes()),
            None => text.into(),
        };
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        format!("<{hex}>")
    }

    /// `what` is what its dictionary has besides.
    pub fn stream(&mut self, what: &str, content: &[u8]) -> u32 {
        let packed = pack(content);
        self.raw(&format!("{what} /Filter /FlateDecode"), &packed)
    }

    pub fn raw(&mut self, what: &str, bytes: &[u8]) -> u32 {
        let number = self.objects.len() as u32 + 1;
        let bytes = match self.lock {
            Some(lock) => lock.close(number, bytes),
            None => bytes.to_vec(),
        };
        let mut all = format!("<<{what} /Length {}>>\nstream\n", bytes.len()).into_bytes();
        all.extend(bytes);
        all.extend(b"\nendstream");
        self.add(all)
    }

    /// Pages by what they draw, what their dictionaries have besides, and their resources. The numbers of them and of the
    /// catalog, which is the last object.
    pub fn pages(&mut self, all: &[(Vec<u8>, &str, &str)], catalog: &str) -> (Vec<u32>, u32) {
        let tree = self.add("");
        let font = self.add("<</Type /Font /Subtype /Type1 /BaseFont /Helvetica>>");
        let mut kids = Vec::new();
        for (content, more, resources) in all {
            let content = self.stream("", content);
            let size = if more.contains("/MediaBox") {
                ""
            } else {
                "/MediaBox [0 0 600 800]"
            };
            kids.push(self.add(format!(
                "<</Type /Page /Parent {tree} 0 R /Contents {content} 0 R {size} {more} \
                 /Resources <</Font <</F1 {font} 0 R>> {resources}>>>>"
            )));
        }
        let list: String = kids.iter().map(|k| format!("{k} 0 R ")).collect();
        let tree_is = format!("<</Type /Pages /Count {} /Kids [{list}]>>", kids.len());
        self.set(tree, tree_is);
        let root = self.add(format!("<</Type /Catalog /Pages {tree} 0 R {catalog}>>"));
        (kids, root)
    }

    pub fn save(&self, root: u32) -> Vec<u8> {
        let mut to = b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".to_vec();
        let mut places = Vec::new();
        let mut trailer = format!("/Root {root} 0 R /ID [<{ID}> <{ID}>] {}", self.trailer);
        if let Some(lock) = self.lock {
            trailer += &format!(" /Encrypt {}", lock.dict());
        }
        let mut inside: Vec<(u32, usize, usize)> = Vec::new();
        let mut more = Vec::new();
        if let Some(each) = self.packed {
            let has_stream = |o: &[u8]| o.ends_with(b"endstream");
            let all: Vec<_> = (1_u32..).zip(&self.objects).collect();
            let small: Vec<_> = all.iter().filter(|(_, o)| !has_stream(o)).collect();
            for some in small.chunks(each) {
                let number = (self.objects.len() + more.len()) as u32 + 1;
                let (mut head, mut body) = (String::new(), Vec::new());
                for (index, (n, object)) in some.iter().enumerate() {
                    head += &format!("{n} {} ", body.len());
                    body.extend(*object);
                    body.push(b' ');
                    inside.push((*n, number as usize, index));
                }
                let first = head.len();
                let mut doc = Doc {
                    objects: vec![Vec::new(); number as usize - 1],
                    lock: self.lock,
                    ..Doc::default()
                };
                let what = format!("/Type /ObjStm /N {} /First {first}", some.len());
                doc.stream(&what, &[head.as_bytes(), &body].concat());
                more.push(doc.objects.pop().unwrap());
            }
        }
        for (n, object) in (1_u32..).zip(self.objects.iter().chain(&more)) {
            places.push(to.len());
            if inside.iter().any(|(i, ..)| *i == n) && self.packed.is_some() {
                continue;
            }
            to.extend(format!("{n} 0 obj\n").as_bytes());
            to.extend(object);
            to.extend(b"\nendobj\n");
        }
        let (table, size) = (to.len(), places.len() + 1);
        if self.packed.is_some() {
            let mut rows = vec![0; 7];
            for (n, at) in (1_u32..).zip(places.iter().chain([&table])) {
                let (kind, one, two) = match inside.iter().find(|(i, ..)| *i == n) {
                    Some((_, pack, index)) => (2, *pack, *index),
                    None => (1, *at, 0),
                };
                rows.push(kind);
                rows.extend((one as u32).to_be_bytes());
                rows.extend((two as u16).to_be_bytes());
            }
            let rows = pack(&rows);
            to.extend(
                format!(
                    "{size} 0 obj\n<</Type /XRef /W [1 4 2] /Size {} /Filter /FlateDecode \
                     {trailer} /Length {}>>\nstream\n",
                    size + 1,
                    rows.len()
                )
                .as_bytes(),
            );
            to.extend(rows);
            to.extend(b"\nendstream\nendobj\n");
        } else {
            to.extend(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
            for at in &places {
                to.extend(format!("{at:010} 00000 n \n").as_bytes());
            }
            to.extend(format!("trailer\n<</Size {size} {trailer}>>\n").as_bytes());
        }
        to.extend(format!("startxref\n{table}\n%%EOF\n").as_bytes());
        to
    }
}

/// What tells one page from the others: as many bars as its number says, in the lower left corner, and a line of text.
pub fn mark(number: u32) -> Vec<u8> {
    let mut all = format!("BT /F1 24 Tf 60 700 Td (Page {number}) Tj ET\n");
    for bit in 0..16 {
        if number >> bit & 1 == 1 {
            all += &format!("{} 20 20 20 re f\n", 40 + bit * 30);
        }
    }
    all.into_bytes()
}

/// So many pages with their marks, from 1 on.
pub fn plain(count: u32) -> Vec<u8> {
    let mut doc = Doc::new();
    let root = doc.marked(count);
    doc.save(root)
}

impl Doc {
    pub fn marked(&mut self, count: u32) -> u32 {
        let all: Vec<_> = (1..=count).map(|n| (mark(n), "", "")).collect();
        self.pages(&all, "").1
    }
}
