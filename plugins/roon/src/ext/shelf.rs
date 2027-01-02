//! External music source browsing, answered in the same browse/load shape that [`crate::finder`] expects.

use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::kit::Backend;
use super::{Heard, Kind, List, Resolved};
use crate::browse::Act;
use crate::finder::Opening;
use crate::link::Input;
use crate::lock;
use crate::tube::deck::Track;

/// How many items to ask for per search category.
const FEW: usize = 20;

#[derive(Clone)]
enum Node {
    Group(&'static str, Kind, String),
    Track(Track, String),
    List(List),
    Whole(&'static str, Arc<Vec<Track>>),
    Does(&'static str, Act, Arc<Vec<Track>>),
}

impl Node {
    fn told(&self, key: String) -> Value {
        let (title, subtitle, image, hint) = match self {
            Node::Group(name, ..) => (*name, "1 Results", None, "list"),
            Node::Track(track, fallback) => (
                track.title.as_str(),
                match track.artist.as_str() {
                    "" => fallback.as_str(),
                    artist => artist,
                },
                track.image.as_ref(),
                "action_list",
            ),
            Node::List(list) => (
                list.title.as_str(),
                list.subtitle.as_str(),
                list.image.as_ref(),
                "list",
            ),
            Node::Whole(name, _) => (*name, "", None, "action_list"),
            Node::Does(name, ..) => (*name, "", None, "action"),
        };
        json!({
            "title": title,
            "subtitle": subtitle,
            "image_key": image,
            "hint": hint,
            "item_key": key,
        })
    }
}

fn acts(tracks: Arc<Vec<Track>>) -> Vec<Node> {
    let all = [
        ("Play Now", Act::Now),
        ("Shuffle", Act::Shuffle),
        ("Add Next", Act::Next),
        ("Queue", Act::Queue),
    ];
    all.into_iter()
        .map(|(name, act)| Node::Does(name, act, tracks.clone()))
        .collect()
}

fn track_nodes(tracks: Vec<Track>, fallback: &str) -> Vec<Node> {
    tracks
        .into_iter()
        .map(|track| Node::Track(track, fallback.to_string()))
        .collect()
}

fn looks_like_link(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.len() < 6 || trimmed.chars().any(char::is_whitespace) {
        return false;
    }
    trimmed.contains("://") || trimmed.contains(':')
}

#[derive(Default)]
struct Session {
    open: Vec<(Vec<Node>, u64)>,
    lists: u64,
}

impl Session {
    fn enter(&mut self, nodes: Vec<Node>) {
        self.lists += 1;
        self.open.push((nodes, self.lists));
    }

    fn about(&self) -> Option<Value> {
        let (nodes, _) = self.open.last()?;
        Some(json!({"level": self.open.len() - 1, "count": nodes.len()}))
    }

    fn load(&self, body: &Value) -> Option<Value> {
        let (nodes, number) = self.open.last()?;
        if body["level"].as_u64()? as usize + 1 != self.open.len() {
            return None;
        }
        let number_of = |name: &str| Some(body[name].as_u64()? as usize);
        let (from, count) = (number_of("offset")?, number_of("count")?);
        let part = nodes.iter().enumerate().skip(from).take(count);
        let part: Vec<Value> = part
            .map(|(n, node)| node.told(format!("{number}:{n}")))
            .collect();
        Some(json!({"list": self.about()?, "items": part}))
    }

    fn picked(&self, key: &str) -> Option<Node> {
        let (nodes, number) = self.open.last()?;
        let (of, at) = key.split_once(':')?;
        (of.parse() == Ok(*number)).then_some(())?;
        nodes.get(at.parse::<usize>().ok()?).cloned()
    }
}

#[derive(Clone)]
pub struct Shelf {
    backend: Arc<dyn Backend>,
    back: Sender<Input>,
    sessions: Arc<Mutex<HashMap<String, Arc<Mutex<Session>>>>>,
}

impl Shelf {
    pub fn new(backend: Arc<dyn Backend>, back: Sender<Input>) -> Shelf {
        Shelf {
            backend,
            back,
            sessions: Arc::default(),
        }
    }

    pub fn call(
        &self,
        method: &'static str,
        body: Value,
        answer: Sender<Value>,
        opening: Option<Opening>,
    ) {
        let own = self.clone();
        std::thread::spawn(move || {
            let wanted = || opening.as_ref().is_none_or(Opening::wanted);
            if let Some(done) = own.answer(method, &body, &wanted) {
                let _ = answer.send(done);
            }
        });
    }

    fn answer(&self, method: &str, body: &Value, wanted: &dyn Fn() -> bool) -> Option<Value> {
        let name = body["multi_session_key"].as_str()?;
        let session = lock(&self.sessions).entry(name.into()).or_default().clone();
        let mut session = lock(&session);
        match method {
            "browse" if wanted() => self.browse(&mut session, body, wanted),
            "load" => session.load(body),
            _ => None,
        }
    }

    fn browse(
        &self,
        session: &mut Session,
        body: &Value,
        wanted: &dyn Fn() -> bool,
    ) -> Option<Value> {
        let fallback = self.backend.source_name();
        let found = if let Some(text) = body["input"].as_str() {
            session.open.clear();
            self.search(text, &fallback)
        } else if let Some(levels) = body["pop_levels"].as_u64() {
            let left = session.open.len().checked_sub(levels as usize)?;
            session.open.truncate(left);
            let (nodes, _) = session.open.pop()?;
            Ok(nodes)
        } else {
            match session.picked(body["item_key"].as_str()?)? {
                Node::Does(_, act, tracks) => {
                    let _ = self.back.send(Input::Ext(Heard::Do(act, tracks)));
                    return Some(json!({"action": "none"}));
                }
                Node::Group(_, kind, text) => {
                    self.backend
                        .search(&text, Some(kind), FEW)
                        .map(|found| match kind {
                            Kind::Track => track_nodes(found.tracks, &fallback),
                            Kind::Album => found.albums.into_iter().map(Node::List).collect(),
                            Kind::Artist => found.artists.into_iter().map(Node::List).collect(),
                            Kind::Playlist => found.playlists.into_iter().map(Node::List).collect(),
                        })
                }
                Node::List(list) => self.list(&list, &fallback),
                Node::Track(track, _) => {
                    let _ = self.back.send(Input::Ext(Heard::Soon(track.clone())));
                    let mut list = acts(Arc::new(vec![track]));
                    list.retain(|node| !matches!(node, Node::Does("Shuffle", ..)));
                    Ok(list)
                }
                Node::Whole(_, tracks) => {
                    let mut list = acts(tracks);
                    list.truncate(4);
                    Ok(list)
                }
            }
        };
        match found {
            Ok(nodes) if wanted() => {
                session.enter(nodes);
                Some(json!({"action": "list", "list": session.about()?}))
            }
            Ok(_) => None,
            Err(fail) => {
                let _ = self.back.send(Input::Ext(Heard::Told(fail.phrase())));
                None
            }
        }
    }

    fn search(&self, text: &str, fallback: &str) -> Result<Vec<Node>, super::Fail> {
        if looks_like_link(text) {
            if let Ok(Some(resolved)) = self.backend.resolve(text) {
                return match resolved {
                    Resolved::Track(track) => Ok(vec![Node::Track(track, fallback.into())]),
                    Resolved::List(list) => Ok(vec![Node::List(list)]),
                };
            }
        }
        let groups = [
            ("Tracks", Kind::Track),
            ("Albums", Kind::Album),
            ("Artists", Kind::Artist),
            ("Playlists", Kind::Playlist),
        ];
        Ok(groups
            .into_iter()
            .map(|(name, kind)| Node::Group(name, kind, text.into()))
            .collect())
    }

    fn list(&self, list: &List, fallback: &str) -> Result<Vec<Node>, super::Fail> {
        let found = self.backend.list(list.kind, &list.id)?;
        let songs = found.tracks;
        if songs.is_empty() {
            return Ok(Vec::new());
        }
        let name = match list.kind {
            Kind::Track | Kind::Album => "Play Album",
            Kind::Artist => "Play Artist",
            Kind::Playlist => "Play Playlist",
        };
        let whole = Node::Whole(name, Arc::new(songs.clone()));
        Ok(std::iter::once(whole)
            .chain(track_nodes(songs, fallback))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_heuristic_matches_urls_and_uris_only() {
        assert!(looks_like_link("https://music.example.com/track/123"));
        assert!(looks_like_link("navidrome:album:42"));
        assert!(!looks_like_link("晴天 周杰伦"));
        assert!(!looks_like_link("a:b"));
        assert!(!looks_like_link("not a:link"));
    }
}
