//! What the plug-in remembers in its own folder, and where the boards are.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::file;
use crate::hand::REACH;

pub struct Store {
    settings: PathBuf,
    /// Where new boards go. It is the person's, not the plug-in's, so it stays when the plug-in goes.
    pub folder: PathBuf,
    /// The board that was open last.
    pub last: Option<PathBuf>,
    /// The person knows that the pen's pressure does not come.
    pub knows: bool,
    /// Which one of [`REACH`]: how much a hand that shakes is held.
    pub steady: usize,
    /// What is seen beside the picture.
    pub beside: Beside,
    /// The row of shots stays up while the film runs.
    pub open: bool,
    /// The lines that divide a picture in three, and those that no screen cuts off.
    pub thirds: bool,
    pub safe: bool,
    /// The pages have lines to write on by hand.
    pub lines: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Beside {
    #[default]
    Nothing,
    /// The shots before and after it.
    Near,
    /// The list of all shots.
    List,
}

impl Beside {
    const NAMES: [(Beside, &str); 2] = [(Beside::Near, "near"), (Beside::List, "list")];
}

impl Store {
    pub fn new(data: &Path) -> Store {
        let settings = data.join("settings.json");
        let all = fs::read(&settings).unwrap_or_default();
        let all: Value = serde_json::from_slice(&all).unwrap_or_default();
        let path = |name: &str| all[name].as_str().map(PathBuf::from);
        let on = |name: &str| all[name].as_bool();
        let beside = Beside::NAMES.iter().find(|n| all["beside"] == n.1);
        Store {
            settings,
            folder: path("folder").unwrap_or_else(|| {
                let documents = documents().unwrap_or_else(|| data.to_path_buf());
                documents.join("分镜速写板")
            }),
            last: path("last"),
            knows: on("knows").unwrap_or(false),
            beside: beside.map_or(Beside::Nothing, |n| n.0),
            open: on("open").unwrap_or(true),
            thirds: on("thirds").unwrap_or(false),
            safe: on("safe").unwrap_or(false),
            lines: on("lines").unwrap_or(true),
            steady: all["steady"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .filter(|n| *n < REACH.len())
                .unwrap_or(2),
        }
    }

    pub fn keep(&self) {
        // One that was put in by hand stays; the usual one is asked for each time.
        let old = fs::read(&self.settings).unwrap_or_default();
        let mut all: Value = serde_json::from_slice(&old).unwrap_or_else(|_| json!({}));
        if !all.is_object() {
            all = json!({});
        }
        all["last"] = json!(self.last);
        all["knows"] = json!(self.knows);
        all["steady"] = json!(self.steady);
        let beside = Beside::NAMES.iter().find(|n| n.0 == self.beside);
        all["beside"] = json!(beside.map(|n| n.1));
        all["open"] = json!(self.open);
        all["thirds"] = json!(self.thirds);
        all["safe"] = json!(self.safe);
        all["lines"] = json!(self.lines);
        let done = self.settings.parent().map_or(Ok(()), fs::create_dir_all);
        let done = done.and_then(|()| file::write(&self.settings, all.to_string().as_bytes()));
        if let Err(e) = done {
            eprintln!("设置没有存下来：{e}");
        }
    }

    /// Nobody has made anything here yet. A stroke that was taken back leaves a file with nothing in it, which does not count.
    pub fn is_new(&self) -> bool {
        // A file with something in it is mostly far larger, and is not read twice to find that out.
        let small = |p: &Path| fs::metadata(p).is_ok_and(|m| m.len() < 1024);
        let nothing = |p: &PathBuf| small(p) && file::open(p).is_ok_and(|b| b.untouched());
        self.last.iter().all(nothing) && file::list(&self.folder).iter().all(nothing)
    }

    /// The name of a new board, that nobody has.
    pub fn fresh(&self) -> PathBuf {
        file::free(&self.folder.join(format!("分镜 {}.{}", today(), file::END)))
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn documents() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Documents, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    // SAFETY: the path is copied and then given back.
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Documents, KF_FLAG_DEFAULT, None).ok()?;
        let copy = std::ffi::OsString::from_wide(path.as_wide());
        CoTaskMemFree(Some(path.0.cast()));
        Some(copy.into())
    }
}

#[cfg(not(windows))]
fn documents() -> Option<PathBuf> {
    None
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn today() -> String {
    // SAFETY: nothing is given, and the date is returned.
    let now = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!("{}-{:02}-{:02}", now.wYear, now.wMonth, now.wDay)
}

#[cfg(not(windows))]
fn today() -> String {
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::Board;
    use crate::file::tests::Folder;

    #[test]
    fn a_folder_put_in_by_hand_stays() {
        let folder = Folder::new("settings");
        let boards = folder.0.join("boards");
        let text = json!({ "folder": boards }).to_string();
        fs::write(folder.0.join("settings.json"), text).unwrap();
        let mut store = Store::new(&folder.0);
        assert_eq!(store.folder, boards);
        store.last = Some(boards.join("a.ftboard"));
        assert_eq!(store.steady, 2);
        assert!(store.open && store.beside == Beside::Nothing);
        (store.knows, store.steady) = (true, 0);
        (store.beside, store.open, store.safe) = (Beside::List, false, true);
        store.lines = false;
        store.keep();
        let again = Store::new(&folder.0);
        assert_eq!((again.folder, again.last), (store.folder, store.last));
        assert!(again.knows && again.steady == 0);
        assert!(again.beside == Beside::List && !again.open);
        assert!(again.safe && !again.thirds && !again.lines);
        // One that is not there is the usual one.
        let text = json!({ "folder": boards, "steady": 9 }).to_string();
        fs::write(folder.0.join("settings.json"), text).unwrap();
        assert_eq!(Store::new(&folder.0).steady, 2);
    }

    #[test]
    fn a_new_board_takes_no_name_that_is_there() {
        let folder = Folder::new("names");
        let text = json!({ "folder": folder.0 }).to_string();
        fs::write(folder.0.join("settings.json"), text).unwrap();
        let store = Store::new(&folder.0);
        let first = store.fresh();
        fs::write(&first, "").unwrap();
        assert_ne!(store.fresh(), first);
        assert_eq!(store.fresh().parent(), first.parent());
    }

    #[test]
    fn nobody_was_here_until_there_is_a_board() {
        let folder = Folder::new("nobody");
        let boards = folder.0.join("boards");
        let text = json!({ "folder": boards }).to_string();
        fs::write(folder.0.join("settings.json"), text).unwrap();
        let mut store = Store::new(&folder.0);
        assert!(store.is_new());
        store.last = Some(boards.join("elsewhere.ftboard"));
        assert!(!store.is_new());
        store.last = None;
        fs::create_dir_all(&boards).unwrap();
        fs::write(boards.join("a.txt"), "").unwrap();
        assert!(store.is_new());
        // What cannot be read may be somebody's.
        let path = boards.join("a.ftboard");
        fs::write(&path, "").unwrap();
        assert!(!store.is_new());
        fs::remove_file(&path).unwrap();

        // One with nothing in it is nobody's work, also when it was open last.
        let mut board = Board::default();
        board.shot_mut(0);
        let (path, seen) = file::save(&board, &path, None).unwrap();
        assert!(store.is_new());
        store.last = Some(path.clone());
        assert!(store.is_new());
        board.film = "信".into();
        file::save(&board, &path, seen).unwrap();
        assert!(!store.is_new());
    }
}
