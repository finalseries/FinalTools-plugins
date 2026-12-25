//! Small pictures of files, as the Explorer shows them. A thread asks for them, since a video may take its time.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;

use gpui::RenderImage;
use image::{Frame, RgbaImage};

use super::Queue;
use crate::win;

/// A file's number and how large its picture is to be.
pub type Of = (u64, u32);

#[derive(Clone)]
pub struct Picture {
    /// Of what is in the file, and not of its kind.
    pub own: bool,
    pub image: Arc<RenderImage>,
}

pub struct Pictures {
    /// None as long as it has not come, or when there is none.
    all: HashMap<Of, Option<Picture>>,
    ask: Sender<(Of, PathBuf)>,
}

impl Pictures {
    /// What comes goes to `to`.
    pub fn new(to: Queue<(Of, Picture)>) -> Pictures {
        let (ask, asked) = channel::<(Of, PathBuf)>();
        std::thread::spawn(move || {
            win::enter();
            for ((id, size), path) in asked {
                let Some(shot) = win::shot(&path, size as i32) else {
                    continue;
                };
                // The bytes are in the window's order already.
                let pixels = RgbaImage::from_raw(shot.width, shot.height, shot.pixels);
                if let Some(pixels) = pixels {
                    let image = Arc::new(RenderImage::new(vec![Frame::new(pixels)]));
                    let own = shot.own;
                    to.put(Some(((id, size), Picture { own, image })));
                }
            }
        });
        let all = HashMap::new();
        Pictures { all, ask }
    }

    /// The one that is there, or it is asked for.
    pub fn get(&mut self, of: Of, path: &std::path::Path) -> Option<Picture> {
        let ask = || {
            let _ = self.ask.send((of, path.into()));
            None
        };
        self.all.entry(of).or_insert_with(ask).clone()
    }

    pub fn came(&mut self, of: Of, picture: Picture) {
        // Unless the file was taken away meanwhile.
        if let Some(place) = self.all.get_mut(&of) {
            *place = Some(picture);
        }
    }

    /// Forgets those of files that are no longer there; the window is to do so, too.
    pub fn keep(&mut self, there: impl Fn(u64) -> bool) -> Vec<Arc<RenderImage>> {
        let gone = self.all.extract_if(|of, _| !there(of.0));
        gone.filter_map(|(_, p)| Some(p?.image)).collect()
    }
}
