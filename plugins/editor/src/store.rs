//! What the plug-in keeps in its own folder: the files opened lately and what was typed but not saved.

use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::LazyLock;
use std::time::SystemTime;

use serde_json::{json, Value};

use crate::file::{replace, Kind};

const RECENT: usize = 12;
const SIGNATURES: usize = 5;

#[derive(Clone, Debug)]
pub struct Store {
    folder: PathBuf,
}

/// Changes that were not saved when the program ended.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub path: Option<PathBuf>,
    /// What the file was then ([`crate::file::File::known`]).
    pub known: u64,
    pub kind: Kind,
    pub body: Body,
    /// What was being typed on a page and is not in the document yet ([`crate::pdf::PdfView::pending`]), or null.
    pub typing: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    /// As it would have been saved.
    Text(String),
    /// The screen's own tree, for one that could not be written as Markdown.
    Tree(String),
    /// A whole file, to be kept.
    Bytes(Rc<[u8]>),
    /// Where one is kept.
    File(PathBuf),
}

/// What the names of this program's drafts begin with. Windows gives the number of a process again, so it has the time too.
static OWN: LazyLock<String> = LazyLock::new(|| {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let now = now.map_or(0, |d| d.as_millis());
    format!("{now}-{}-", std::process::id())
});

impl Store {
    pub fn new(folder: &Path) -> Store {
        Store {
            folder: folder.into(),
        }
    }

    pub fn backups(&self) -> PathBuf {
        self.folder.join("backups")
    }

    fn drafts(&self) -> PathBuf {
        self.folder.join("drafts")
    }

    fn state(&self) -> Value {
        let file = fs::read(self.folder.join("state.json")).unwrap_or_default();
        serde_json::from_slice(&file).unwrap_or(Value::Null)
    }

    pub fn recent(&self) -> Vec<PathBuf> {
        let state = self.state();
        let all = state["recent"].as_array().into_iter().flatten();
        all.filter_map(|p| p.as_str().map(PathBuf::from)).collect()
    }

    /// How large the text is shown.
    pub fn zoom(&self) -> f32 {
        let zoom = self.state()["zoom"].as_f64().unwrap_or(1.);
        (zoom as f32).clamp(0.5, 3.)
    }

    pub fn set_zoom(&self, zoom: f32) {
        self.set("zoom", json!(zoom));
    }

    pub fn opened(&self, path: &Path) {
        let mut all = self.recent();
        all.retain(|p| p != path);
        all.insert(0, path.into());
        all.truncate(RECENT);
        self.set_recent(&all);
    }

    pub fn forget(&self, path: &Path) {
        let mut all = self.recent();
        all.retain(|p| p != path);
        self.set_recent(&all);
    }

    fn set_recent(&self, all: &[PathBuf]) {
        let all: Vec<_> = all.iter().filter_map(|p| p.to_str()).collect();
        self.set("recent", json!(all));
    }

    /// Whether something is shown that can be put away, such as the pages beside a PDF.
    pub fn on(&self, name: &str) -> bool {
        self.state()[name].as_bool().unwrap_or(true)
    }

    pub fn set(&self, name: &str, value: Value) {
        let mut state = self.state();
        if !state.is_object() {
            state = json!({});
        }
        state[name] = value;
        let _ = fs::create_dir_all(&self.folder);
        // Not to have it is no reason to disturb.
        let _ = replace(
            &self.folder.join("state.json"),
            state.to_string().as_bytes(),
        );
    }

    /// The signatures that were kept, the newest first.
    pub fn signatures(&self) -> Vec<PathBuf> {
        let folder = fs::read_dir(self.folder.join("signatures"));
        let files = folder.into_iter().flatten().flatten().map(|f| f.path());
        let mut all: Vec<_> = files
            .filter(|f| f.extension().is_some_and(|e| e == "png"))
            .collect();
        all.sort();
        all.reverse();
        all
    }

    /// Keeps a signature, a PNG file. The oldest goes when there are many.
    pub fn sign(&self, png: &[u8]) {
        let folder = self.folder.join("signatures");
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        let name = format!("{:013}.png", now.map_or(0, |d| d.as_millis()));
        if fs::create_dir_all(&folder).is_ok() && replace(&folder.join(name), png).is_ok() {
            for old in self.signatures().iter().skip(SIGNATURES) {
                let _ = fs::remove_file(old);
            }
        }
    }

    /// A place for one window's draft.
    pub fn place(&self) -> PathBuf {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        loop {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let place = self.drafts().join(format!("{}{n}.json", *OWN));
            if !place.exists() {
                return place;
            }
        }
    }

    pub fn keep(&self, place: &Path, draft: &Draft) -> bool {
        if fs::create_dir_all(self.drafts()).is_err() {
            return false;
        }
        let (tree, body) = match &draft.body {
            Body::Text(text) => (false, &**text),
            Body::Tree(tree) => (true, &**tree),
            Body::File(_) | Body::Bytes(_) => (false, ""),
        };
        // The one that was kept before stays whole until this one is.
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let whole = (0..).find_map(|_| {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let whole = place.with_extension(format!("{n}.bin"));
            (!whole.exists()).then_some(whole)
        });
        let Some(whole) = whole else {
            return false;
        };
        let done = match &draft.body {
            Body::Bytes(bytes) => replace(&whole, bytes).is_ok(),
            Body::File(from) => fs::copy(from, &whole).is_ok(),
            _ => true,
        };
        let name = whole.file_name().and_then(|n| n.to_str());
        let draft = json!({
            "file": name.filter(|_| !draft.kind.text()),
            "path": draft.path.as_deref().and_then(Path::to_str),
            "known": draft.known,
            "kind": draft.kind.end(),
            "tree": tree,
            "body": body,
            "typing": draft.typing,
        });
        let done = done && replace(place, draft.to_string().as_bytes()).is_ok();
        for file in files(place) {
            if (file == whole) != done {
                let _ = fs::remove_file(file);
            }
        }
        done
    }

    pub fn unkeep(place: &Path) {
        let _ = fs::remove_file(place);
        for file in files(place) {
            let _ = fs::remove_file(file);
        }
    }

    /// The drafts earlier programs left.
    pub fn left(&self) -> Vec<(PathBuf, Draft)> {
        let files = fs::read_dir(self.drafts()).into_iter().flatten().flatten();
        let mut all: Vec<_> = files
            .filter(|f| {
                let name = f.file_name();
                let name = name.to_string_lossy();
                name.ends_with(".json") && !name.starts_with(&*OWN)
            })
            .filter_map(|f| Some((f.path(), draft(&f.path())?)))
            .collect();
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all
    }
}

/// The files with the bytes of a draft: its last one, and maybe one that was to be the next.
fn files(place: &Path) -> Vec<PathBuf> {
    let stem = place.file_stem().unwrap_or_default().to_string_lossy();
    let folder = place.parent().map(fs::read_dir);
    let files = folder.into_iter().flatten().flatten().flatten();
    let of = |name: &str| {
        let rest = name.strip_prefix(&*stem);
        let number = rest.and_then(|r| r.strip_prefix('.')?.strip_suffix(".bin"));
        rest == Some(".bin")
            || number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    };
    files
        .filter(|f| of(&f.file_name().to_string_lossy()))
        .map(|f| f.path())
        .collect()
}

fn draft(place: &Path) -> Option<Draft> {
    let file: Value = serde_json::from_slice(&fs::read(place).ok()?).ok()?;
    let body = file["body"].as_str()?.to_owned();
    let kind = match file["kind"].as_str() {
        Some("md") => Kind::Markdown,
        Some("docx") => Kind::Word,
        Some("pdf") => Kind::Pdf,
        Some(_) => Kind::Text,
        // As the first version wrote it.
        None if file["markdown"].as_bool()? => Kind::Markdown,
        None => Kind::Text,
    };
    let whole = match file["file"].as_str() {
        Some(name) => place.with_file_name(Path::new(name).file_name()?),
        // As it was before each had a name of its own.
        None => place.with_extension("bin"),
    };
    Some(Draft {
        path: file["path"].as_str().map(PathBuf::from),
        known: file["known"].as_u64()?,
        typing: file["typing"].clone(),
        kind,
        body: if !kind.text() {
            whole.exists().then_some(Body::File(whole))?
        } else if file["tree"].as_bool()? {
            Body::Tree(body)
        } else {
            Body::Text(body)
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drafts_and_recent_files_outlive_the_program() {
        let folder = std::env::temp_dir().join(format!("ft-editor-store-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let store = Store::new(&folder);
        assert_eq!((store.recent(), store.zoom()), (vec![], 1.));
        for i in 0..20 {
            store.opened(Path::new(&format!("C:\\{}.md", i % 15)));
        }
        store.set_zoom(1.5);
        assert_eq!(store.recent().len(), RECENT);
        assert_eq!(store.recent()[0], Path::new("C:\\4.md"));
        store.forget(Path::new("C:\\4.md"));
        assert_eq!((store.recent().len(), store.zoom()), (RECENT - 1, 1.5));

        let draft = Draft {
            path: None,
            known: u64::MAX,
            kind: Kind::Markdown,
            body: Body::Text("字\n".into()),
            typing: Value::Null,
        };
        assert!(store.keep(&store.place(), &draft));
        assert_eq!(store.left(), vec![], "its own are not left over");
        // One of an earlier program that had the same number.
        let earlier = format!("0-{}-0.json", std::process::id());
        assert!(store.keep(&folder.join("drafts").join(earlier), &draft));
        fs::write(folder.join("drafts").join("0-1.json"), b"{").unwrap();
        assert_eq!(store.left().len(), 1);
        assert_eq!(store.left()[0].1, draft);
        // One that is no text has a file of its own. This one is the last by its name, whatever the number above is.
        let place = folder.join("drafts").join("1-2.json");
        let word = Draft {
            kind: Kind::Word,
            body: Body::Bytes(Rc::from(&b"PK"[..])),
            typing: json!({"text": "x"}),
            ..draft
        };
        assert!(store.keep(&place, &word));
        let left = store.left().pop().unwrap();
        let Body::File(whole) = &left.1.body else {
            panic!("{left:?}")
        };
        assert_eq!(fs::read(whole).unwrap(), b"PK");
        assert_eq!(left.1.typing["text"], "x");
        let others = ["1-2.backup.bin", "1-2..bin"].map(|n| folder.join("drafts").join(n));
        others.iter().for_each(|o| fs::write(o, b"x").unwrap());
        // One that cannot be kept leaves the last one as it was; the next takes its place.
        let lost = Draft {
            path: Some("C:\\other.pdf".into()),
            body: Body::File(folder.join("none")),
            ..word.clone()
        };
        assert!(!store.keep(&place, &lost));
        assert_eq!(store.left().pop().unwrap(), left);
        let more = Draft {
            body: Body::Bytes(Rc::from(&b"PK2"[..])),
            ..word.clone()
        };
        assert!(store.keep(&place, &more) && !whole.exists());
        // One that was read is kept in another place.
        let read = store.left().pop().unwrap().1;
        let other = folder.join("drafts").join("1-3.json");
        assert!(store.keep(&other, &read));
        Store::unkeep(&place);
        let left = store.left().pop().unwrap();
        let Body::File(whole) = &left.1.body else {
            panic!("{left:?}")
        };
        assert_eq!((&left.0, fs::read(whole).unwrap()), (&other, b"PK2".into()));
        assert!(others.iter().all(|o| o.exists()), "not its own");
        Store::unkeep(&other);
        assert!(!whole.exists());
        // As the version before kept it.
        let old = r#"{"path":null,"known":1,"kind":"docx","tree":false,"body":""}"#;
        fs::write(&place, old).unwrap();
        let whole = &place.with_extension("bin");
        fs::write(whole, b"PK").unwrap();
        assert_eq!(
            store.left().pop().unwrap().1.body,
            Body::File(whole.clone())
        );
        Store::unkeep(&place);
        assert!(!whole.exists() && store.left().len() == 1);
        // What the first version wrote.
        let old = r#"{"path":null,"known":1,"markdown":true,"tree":false,"body":"x"}"#;
        fs::write(&place, old).unwrap();
        assert_eq!(store.left()[1].1.kind, Kind::Markdown);

        assert!(store.on("pages"));
        store.set("pages", json!(false));
        assert!(!store.on("pages") && store.zoom() == 1.5);
        fs::remove_dir_all(&folder).unwrap();
    }
}
