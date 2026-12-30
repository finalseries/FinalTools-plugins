//! What may go to the recycle bin. When in doubt it may not.

use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// After one question.
    Allowed,
    /// After a question that says what may stop working, for this reason (a short Chinese sentence for the person).
    Careful(&'static str),
    /// Never, for this reason (the same).
    Never(&'static str),
}

/// The places of this computer the rules are about. The tests have others.
#[derive(Clone, Debug, Default)]
pub struct Places {
    pub windows: Vec<PathBuf>,
    pub programs: Vec<PathBuf>,
    pub program_data: Vec<PathBuf>,
    /// The folder of all profiles, `C:\Users`.
    pub profiles: Option<PathBuf>,
    pub profile: Option<PathBuf>,
    /// 桌面, 文档, 下载 and the like, wherever the person moved them.
    pub personal: Vec<PathBuf>,
    /// The folder FinalTools and this plug-in run from, and their data.
    pub own: Vec<PathBuf>,
}

impl Places {
    pub fn of_this_computer() -> Places {
        todo!()
    }
}

/// By the path as it really is on the disk: the caller asks right before it acts, too.
pub fn verdict(_path: &Path, _places: &Places) -> Verdict {
    todo!()
}
