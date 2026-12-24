//! 文件预览, in three roles that are three processes of the one program:
//!
//! - the plug-in ([`Preview`]), which stays with FinalTools and holds nothing of any file;
//! - the preview itself ([`show`]), which lives from the first file to the close, so that all it took goes with it;
//! - a reader for each file (`safe_read::worker`), which may crash or hang on it.
//!
//! There is no window and no decoder yet. In place of the one is the plug-in's panel, which says what a window would, and in
//! place of the other [`Count`], which reads a file and says how much that was.

#![cfg(windows)]
#![forbid(unsafe_code)]

mod count;
mod panel;
mod shown;

use std::path::Path;

use ft_plugin_guest::core::protocol::ToPlugin;
use ft_plugin_guest::core::ui::Event;
use ft_plugin_guest::{Host, Plugin};

pub use count::Count;
pub use shown::{show, READ, SHOW};
use shown::{Order, Preview as Process};

pub struct Preview {
    process: Process,
}

impl Default for Preview {
    /// `ft_plugin_guest::run` has a panic written to `crash.txt`, message and all, and calls this next. What a panic says may
    /// have a file's name in it, so that is undone before anything else.
    fn default() -> Preview {
        safe_read::quiet();
        Preview {
            process: Process::default(),
        }
    }
}

impl Plugin for Preview {
    fn handle(&mut self, message: ToPlugin, _: &[u8], host: &mut Host) {
        match message {
            ToPlugin::Open { .. } => self.process.open(host.remote()),
            ToPlugin::Event { event } => {
                let order = match event {
                    Event::Dropped { files, .. } => files.into_iter().next().map(|file| {
                        let (name, size) = (file.name, file.size);
                        match file.path {
                            Some(path) => Order::File(path),
                            None => Order::Item { name, size },
                        }
                    }),
                    Event::Clicked { id } if id == panel::RELOAD => Some(Order::Reload),
                    Event::Clicked { id } if id == panel::FETCH => Some(Order::Fetch),
                    _ => None,
                };
                if let Some(order) = order {
                    self.process.tell(&order, &problems(host.data_dir()));
                }
            }
            ToPlugin::Close => self.process.close(),
            _ => {}
        }
    }

    fn quit(&mut self, _: &mut Host) {
        self.process.end();
    }
}

fn problems(data: &Path) -> std::path::PathBuf {
    data.join("problems")
}
