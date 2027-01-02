//! For the pictures in the store (`docs/store.md`): a plug-in's test brings its panel into a state worth showing, and what
//! it sent is written to a folder, from which FinalTools draws it (`tools/shots.ps1`).

use std::path::PathBuf;

use ft_plugin_core::protocol::{FileId, FromPlugin};
use ft_plugin_core::ui::{Picture, Tree};
use serde_json::{json, Value};

pub const FOLDER: &str = "FT_STORE_SHOTS";

pub struct Shots {
    folder: PathBuf,
    /// The plug-in's name, which the input window has on its chip.
    chip: Value,
    /// Whether its panel has the large window.
    large: bool,
    /// Whether what is typed may have line breaks.
    lines: bool,
    pictures: Vec<(Picture, Vec<u8>)>,
    tree: Option<Tree>,
}

impl Shots {
    /// None without a folder in [`FOLDER`]: there is nothing to do then. The plug-in is in the language of `lang::VARIABLE`,
    /// `en` for the English pictures.
    pub fn of(id: &'static str) -> Option<Shots> {
        let folder = PathBuf::from(std::env::var_os(FOLDER)?).join(id);
        lang::inherit();
        std::fs::create_dir_all(&folder).unwrap();
        let manifest = crate::workspace().join(format!("plugins/{id}/plugin.json"));
        let manifest: Value = serde_json::from_slice(&std::fs::read(manifest).unwrap()).unwrap();
        let is_english = lang::current() == lang::Lang::En;
        Some(Shots {
            folder,
            chip: if is_english {
                &manifest["en"]
            } else {
                &manifest
            }["name"]
                .clone(),
            large: manifest["large"] == true,
            lines: manifest["lines"] == true,
            pictures: Vec::new(),
            tree: None,
        })
    }

    /// What the plug-in sent since the call before.
    pub fn take(&mut self, sent: impl IntoIterator<Item = (FromPlugin, Vec<u8>)>) {
        for (message, payload) in sent {
            match message {
                FromPlugin::Ui { tree } => self.tree = Some(tree),
                FromPlugin::Picture { picture } => self.have(Picture::Sent { picture }, payload),
                _ => {}
            }
        }
    }

    /// The person handed the plug-in this file, or it wrote it: the host shows it by its number.
    pub fn file(&mut self, file: FileId, bytes: Vec<u8>) {
        self.have(Picture::File { file }, bytes);
    }

    fn have(&mut self, picture: Picture, bytes: Vec<u8>) {
        self.pictures.retain(|(p, _)| *p != picture);
        self.pictures.push((picture, bytes));
    }

    /// The panel with `typed` in the input window, and its pictures beside it in the plug-in's folder.
    pub fn save(&self, name: &str, typed: &str) {
        let tree = self.tree.as_ref().expect("a panel");
        assert_eq!(tree.check(), Ok(()));
        let picture = |(number, (picture, bytes)): (usize, &(Picture, Vec<u8>))| {
            let file = format!("panel-{name}.{number}.img");
            std::fs::write(self.folder.join(&file), bytes).unwrap();
            json!([picture, file])
        };
        let pictures: Vec<Value> = self.pictures.iter().enumerate().map(picture).collect();
        let all = json!({ "chip": self.chip, "large": self.large, "lines": self.lines, "typed": typed, "tree": tree, "pictures": pictures });
        let file = self.folder.join(format!("panel-{name}.json"));
        std::fs::write(file, all.to_string()).unwrap();
    }
}

/// One of the pictures in `tools/shots/samples`.
pub fn sample(name: &str) -> Vec<u8> {
    let path = crate::workspace().join("tools/shots/samples").join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}
