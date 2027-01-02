//! The pictures of a plug-in's panel. FinalTools lets go of a picture as soon as a tree does not show it
//! (`docs/08-plugins/panel.md` there), without a word to the plug-in: one that sends each picture once has blank squares
//! after a page without them, or after a word that is not understood while it is being typed.
//!
//! So a panel gives its pictures and its trees to [`Pictures`], which sends every picture ahead of a tree that shows it
//! and that FinalTools does not have it for.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ft_plugin_guest::core::protocol::{FromPlugin, PictureId};
use ft_plugin_guest::core::ui::{Kind, Node, Picture, Tree};
use ft_plugin_guest::Remote;

/// The pictures of one opening of a panel: the next one begins with none.
#[derive(Default)]
pub struct Pictures {
    /// The newest under each number.
    kept: BTreeMap<u32, Arc<[u8]>>,
    /// The numbers the last tree shows.
    shown: BTreeSet<u32>,
}

impl Pictures {
    /// This is the picture `id` from now on. It is sent at once when it is shown already, or else with the tree that shows
    /// it.
    pub fn put(&mut self, remote: &Remote, id: PictureId, bytes: impl Into<Arc<[u8]>>) {
        self.kept.insert(id.0, bytes.into());
        if self.shown.contains(&id.0) {
            self.send(remote, id.0);
        }
    }

    /// Drop the bytes for a retired number. The last tree still counts as showing it so a replacement
    /// under the same number before the next tree is sent at once.
    pub fn remove(&mut self, id: PictureId) {
        self.kept.remove(&id.0);
    }

    /// Sends `tree`, and ahead of it the pictures it shows that are not there.
    pub fn show(&mut self, remote: &Remote, tree: Tree) {
        let next = shown(&tree);
        for &id in next.difference(&self.shown) {
            self.send(remote, id);
        }
        self.shown = next;
        remote.ui(tree);
    }

    fn send(&self, remote: &Remote, id: u32) {
        if let Some(bytes) = self.kept.get(&id) {
            let picture = PictureId(id);
            remote.send(&FromPlugin::Picture { picture }, bytes);
        }
    }
}

/// The numbers of the plug-in's own pictures in `tree`.
pub fn shown(tree: &Tree) -> BTreeSet<u32> {
    fn look(node: &Node, found: &mut BTreeSet<u32>) {
        let mut add = |picture: &Picture| {
            if let Picture::Sent { picture } = picture {
                found.insert(picture.0);
            }
        };
        match &node.kind {
            Kind::Column { children } | Kind::Row { children } => {
                children.iter().for_each(|child| look(child, found));
            }
            Kind::Picture { picture, .. } | Kind::Icon { picture } => add(picture),
            Kind::List { rows } => rows.iter().filter_map(|r| r.icon.as_ref()).for_each(add),
            Kind::Dials { dials, rest, .. } => {
                dials
                    .iter()
                    .chain(rest)
                    .filter_map(|d| d.icon.as_ref())
                    .for_each(add);
            }
            Kind::Switches { switches, .. } => switches
                .iter()
                .filter_map(|s| s.icon.as_ref())
                .for_each(add),
            Kind::Gallery { tiles, .. } => {
                tiles
                    .iter()
                    .filter_map(|t| t.picture.as_ref())
                    .for_each(add);
            }
            _ => {}
        }
    }
    let mut found = BTreeSet::new();
    look(&tree.root, &mut found);
    found
}

/// For a plug-in's tests: what FinalTools has of its pictures.
#[derive(Default)]
pub struct Screen {
    there: BTreeMap<u32, Vec<u8>>,
    shown: BTreeSet<u32>,
}

impl Screen {
    /// Takes what the plug-in sent, as FinalTools does.
    pub fn take<'a>(&mut self, sent: impl IntoIterator<Item = &'a (FromPlugin, Vec<u8>)>) {
        for (message, bytes) in sent {
            match message {
                FromPlugin::Picture { picture } => {
                    self.there.insert(picture.0, bytes.clone());
                }
                FromPlugin::Ui { tree } => {
                    self.shown = shown(tree);
                    self.there.retain(|id, _| self.shown.contains(id));
                }
                _ => {}
            }
        }
    }

    /// The pictures shown, by their numbers; none for one that is a blank square.
    pub fn pictures(&self) -> impl Iterator<Item = (u32, Option<&[u8]>)> {
        let bytes = |id: &u32| (*id, self.there.get(id).map(Vec::as_slice));
        self.shown.iter().map(bytes)
    }

    /// The numbers of the blank squares.
    pub fn blank(&self) -> Vec<u32> {
        let blank = self.pictures().filter(|(_, bytes)| bytes.is_none());
        blank.map(|(id, _)| id).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_plugin_guest::core::ui::{Dial, ListRow, Tile, TileState};
    use ft_plugin_guest::{sent, Host};

    fn node(id: &str, kind: Kind) -> Node {
        let id = id.into();
        Node { id, kind }
    }

    fn icon(id: u32) -> Option<Picture> {
        let picture = PictureId(id);
        Some(Picture::Sent { picture })
    }

    fn tree(ids: &[u32]) -> Tree {
        let row = |id: &u32| ListRow {
            id: id.to_string(),
            icon: icon(*id),
            title: String::new(),
            subtitle: String::new(),
            right: String::new(),
            buttons: vec![],
        };
        let rows = ids.iter().map(row).collect();
        Tree {
            root: node("list", Kind::List { rows }),
        }
    }

    /// The numbers of the pictures sent since the last call, and whether a tree came after them.
    fn told() -> (Vec<u32>, bool) {
        let sent = sent();
        let pictures = sent.iter().filter_map(|(message, _)| match message {
            FromPlugin::Picture { picture } => Some(picture.0),
            _ => None,
        });
        let last = sent.last().map(|(message, _)| message);
        let tree = matches!(last, Some(FromPlugin::Ui { .. }));
        (pictures.collect(), tree)
    }

    #[test]
    fn one_that_was_let_go_is_sent_again_with_the_tree_that_shows_it() {
        let remote = Host::default().remote();
        let mut pictures = Pictures::default();
        pictures.put(&remote, PictureId(1), *b"one");
        pictures.put(&remote, PictureId(2), *b"two");
        assert_eq!(told(), (vec![], false), "nothing shows them");
        pictures.show(&remote, tree(&[1]));
        assert_eq!(told(), (vec![1], true));
        pictures.show(&remote, tree(&[1, 2]));
        assert_eq!(told(), (vec![2], true), "the first is still there");
        pictures.show(&remote, tree(&[]));
        assert_eq!(told(), (vec![], true));
        pictures.show(&remote, tree(&[2, 1]));
        assert_eq!(told(), (vec![1, 2], true));
    }

    #[test]
    fn the_small_cards_of_dials_have_theirs() {
        let dial = |id| Dial {
            id: format!("{id}"),
            icon: icon(id),
            ..Dial::default()
        };
        let kind = Kind::Dials {
            dials: vec![dial(1)],
            rest: vec![dial(2), dial(1), dial(3)],
            stays: false,
        };
        let root = node("dials", kind);
        assert_eq!(shown(&Tree { root }), [1, 2, 3].into());
    }

    #[test]
    fn one_that_comes_late_or_anew_is_sent_when_it_is_shown() {
        let remote = Host::default().remote();
        let mut pictures = Pictures::default();
        let mut screen = Screen::default();
        pictures.show(&remote, tree(&[1]));
        screen.take(&sent());
        assert_eq!(screen.blank(), [1]);
        for bytes in [*b"old", *b"new"] {
            pictures.put(&remote, PictureId(1), bytes);
            screen.take(&sent());
            assert_eq!(
                screen.pictures().collect::<Vec<_>>(),
                [(1, Some(&bytes[..]))]
            );
        }
        pictures.show(&remote, tree(&[1]));
        assert_eq!(told(), (vec![], true), "the replacement was already sent");
        pictures.remove(PictureId(1));
        pictures.put(&remote, PictureId(1), *b"next");
        assert_eq!(told(), (vec![1], false), "still shown under this number");
        pictures.show(&remote, tree(&[]));
        pictures.put(&remote, PictureId(1), *b"now");
        pictures.show(&remote, tree(&[1]));
        screen.take(&sent());
        assert_eq!(
            screen.pictures().collect::<Vec<_>>(),
            [(1, Some(&b"now"[..]))]
        );
    }

    #[test]
    fn every_place_for_a_picture_is_looked_at() {
        let picture = |id| icon(id).unwrap();
        let tile = |id: u32| Tile {
            id: id.to_string(),
            picture: icon(id),
            label: String::new(),
            state: TileState::Ready,
        };
        let large = Kind::Picture {
            picture: picture(1),
            caption: String::new(),
            large: true,
            spots: vec![],
        };
        let gallery = Kind::Gallery {
            tiles: vec![tile(3), tile(4)],
            columns: 2,
            chosen: String::new(),
        };
        let row = Kind::Row {
            children: vec![
                node(
                    "icon",
                    Kind::Icon {
                        picture: picture(2),
                    },
                ),
                node("gallery", gallery),
                tree(&[5]).root,
            ],
        };
        let children = vec![node("large", large), node("row", row)];
        let root = node("all", Kind::Column { children });
        assert_eq!(shown(&Tree { root }), BTreeSet::from([1, 2, 3, 4, 5]));
    }
}
