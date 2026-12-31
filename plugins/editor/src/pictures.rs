//! The pictures of a document, for its view.

use std::borrow::Cow;

pub use documents::pictures::name;
use gpui::{AssetSource, SharedString};

pub struct Pictures;

impl AssetSource for Pictures {
    fn load(&self, name: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(documents::pictures::load(name)?.map(Cow::Owned))
    }

    fn list(&self, _: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}
