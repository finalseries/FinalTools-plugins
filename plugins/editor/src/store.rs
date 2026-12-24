//! What the plug-in keeps in its own folder: the files opened lately and what was typed but not saved.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::LazyLock;
use std::time::SystemTime;

use serde_json::{json, Value};

use crate::file::{replace, Kind};

const RECENT: usize = 12;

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
}

#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    /// As it would have been saved.
    Text(String),
    /// The screen's own tree, for one that could not be written as Markdown.
    Tree(String),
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
        self.write_state(&self.recent(), zoom);
    }

    pub fn opened(&self, path: &Path) {
        let mut all = self.recent();
        all.retain(|p| p != path);
        all.insert(0, path.into());
        all.truncate(RECENT);
        self.write_state(&all, self.zoom());
    }

    pub fn forget(&self, path: &Path) {
        let mut all = self.recent();
        all.retain(|p| p != path);
        self.write_state(&all, self.zoom());
    }

    fn write_state(&self, recent: &[PathBuf], zoom: f32) {
        let recent: Vec<_> = recent.iter().filter_map(|p| p.to_str()).collect();
        let state = json!({ "recent": recent, "zoom": zoom });
        let _ = fs::create_dir_all(&self.folder);
        // Not to have it is no reason to disturb.
        let _ = replace(
            &self.folder.join("state.json"),
            state.to_string().as_bytes(),
        );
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
        let (tree, body) = match &draft.body {
            Body::Text(text) => (false, text),
            Body::Tree(tree) => (true, tree),
        };
        let draft = json!({
            "path": draft.path.as_deref().and_then(Path::to_str),
            "known": draft.known,
            "markdown": draft.kind == Kind::Markdown,
            "tree": tree,
            "body": body,
        });
        fs::create_dir_all(self.drafts()).is_ok()
            && replace(place, draft.to_string().as_bytes()).is_ok()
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
            .filter_map(|f| Some((f.path(), draft(&fs::read(f.path()).ok()?)?)))
            .collect();
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all
    }
}

fn draft(bytes: &[u8]) -> Option<Draft> {
    let file: Value = serde_json::from_slice(bytes).ok()?;
    let body = file["body"].as_str()?.to_owned();
    Some(Draft {
        path: file["path"].as_str().map(PathBuf::from),
        known: file["known"].as_u64()?,
        kind: if file["markdown"].as_bool()? {
            Kind::Markdown
        } else {
            Kind::Text
        },
        body: if file["tree"].as_bool()? {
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
        };
        assert!(store.keep(&store.place(), &draft));
        assert_eq!(store.left(), vec![], "its own are not left over");
        // One of an earlier program that had the same number.
        let earlier = format!("0-{}-0.json", std::process::id());
        assert!(store.keep(&folder.join("drafts").join(earlier), &draft));
        fs::write(folder.join("drafts").join("0-1.json"), b"{").unwrap();
        assert_eq!(store.left().len(), 1);
        assert_eq!(store.left()[0].1, draft);
        fs::remove_dir_all(&folder).unwrap();
    }
}
