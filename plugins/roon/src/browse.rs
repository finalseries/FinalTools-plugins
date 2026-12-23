//! Searching: what is asked of the server's browser and what it answers. The server keeps the place, a list and those it
//! was reached through; an item's key is good for as long as the list it came with.

use serde::Deserialize;
use serde_json::{json, Value};

use crate::zones::clean;

pub const SERVICE: &str = "com.roonlabs.browse:1";
const HIERARCHY: &str = "search";
/// Keeps this apart from another panel's or program's place.
const SESSION: &str = "finaltools";
/// Items asked for at once.
const PART: usize = 100;

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Search(String),
    /// The item with this key: a list, or something to do.
    Open(String),
    Back,
}

/// A list and as much of it as came.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    pub title: String,
    /// How many lists it was reached through.
    pub level: u64,
    /// How many there are, and the first of them.
    pub count: usize,
    /// As the server counts them, also those that are not kept.
    pub loaded: usize,
    pub items: Vec<Item>,
}

impl Page {
    /// The key of the one thing there is to open, if this list is no more than a step on the way to it: a song leads to a
    /// list of itself, and that one to what can be done with it.
    pub fn only(&self) -> Option<&String> {
        match self.items.as_slice() {
            [item] if self.count == 1 && item.list => item.key.as_ref(),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub title: String,
    pub subtitle: String,
    /// None for one that is only there to be read.
    pub key: Option<String>,
    pub image: Option<String>,
    /// It does something, and leads to no list.
    pub action: bool,
    /// It leads to a list and does nothing else. The server may leave open which of the two it is.
    pub list: bool,
}

/// What became of a step.
#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    Page(Page),
    /// More of the same list.
    More(Page),
    /// It is done, and the list is as it was.
    Done,
    Said {
        text: String,
        error: bool,
    },
    Failed,
}

/// The answer to a step: the end of it, or the level of the list there is to load.
pub fn answer(good: bool, body: &Value) -> Result<u64, Heard> {
    if !good {
        return Err(Heard::Failed);
    }
    match body["action"].as_str() {
        Some("list") => Ok(body["list"]["level"].as_u64().unwrap_or(0)),
        Some("message") => Err(Heard::Said {
            text: clean(body["message"].as_str().unwrap_or_default()),
            error: body["is_error"] == true,
        }),
        _ => Err(Heard::Done),
    }
}

/// The body of a step's request. What is played plays in the zone of `output`; back is so many levels.
pub fn step(step: &Step, output: &str, back: u64) -> Value {
    let mut body = json!({
        "hierarchy": HIERARCHY, "multi_session_key": SESSION, "zone_or_output_id": output,
    });
    match step {
        Step::Search(text) => {
            body["input"] = json!(text);
            body["pop_all"] = json!(true);
        }
        Step::Open(key) => body["item_key"] = json!(key),
        Step::Back => body["pop_levels"] = json!(back),
    }
    body
}

pub fn load(level: u64, from: usize) -> Value {
    json!({
        "hierarchy": HIERARCHY, "multi_session_key": SESSION, "level": level, "offset": from, "count": PART,
    })
}

/// The part of a list that starts at `from`.
pub fn page(body: &Value, from: usize) -> Option<Page> {
    #[derive(Deserialize)]
    struct Told {
        title: Option<String>,
        subtitle: Option<String>,
        item_key: Option<String>,
        image_key: Option<String>,
        hint: Option<String>,
        input_prompt: Option<Value>,
    }
    let all = body["items"].as_array()?;
    let loaded = from + all.len();
    let list = &body["list"];
    let count = list["count"].as_u64().map_or(loaded, |c| c as usize);
    let items = all.iter().filter_map(|item| {
        let told = Told::deserialize(item).ok()?;
        let hint = told.hint.as_deref();
        // One that asks for a text is another search, and this panel has its own field for that.
        let key = told
            .item_key
            .filter(|_| hint != Some("header") && told.input_prompt.is_none());
        let title = clean(&told.title.unwrap_or_default());
        let subtitle = clean(&told.subtitle.unwrap_or_default());
        // How the server says that there is nothing. A song of that name comes with more.
        let alone = loaded == 1 && count == 1 && subtitle.is_empty() && hint.is_none();
        let nothing = alone && title == "No Results";
        Some(Item {
            title: match nothing {
                true => "没有找到".into(),
                false => said(&title, &subtitle, hint).unwrap_or(title),
            },
            subtitle: counted(&subtitle).unwrap_or(subtitle),
            key: key.filter(|_| !nothing),
            image: told.image_key,
            action: hint == Some("action"),
            list: matches!(hint, Some("list" | "action_list")),
        })
    });
    let title = clean(list["title"].as_str().unwrap_or_default());
    let subtitle = list["subtitle"].as_str().unwrap_or_default();
    let hint = list["hint"].as_str().or(Some("list"));
    Some(Page {
        title: said(&title, subtitle, hint).unwrap_or(title),
        level: list["level"].as_u64().unwrap_or(0),
        count,
        loaded,
        items: items.collect(),
    })
}

/// The server's own words, which are English whatever language Roon has. Names of music are left as they are, so each is
/// taken for one of them only where it stands for it.
fn said(title: &str, subtitle: &str, hint: Option<&str>) -> Option<String> {
    let known = match (hint, title) {
        (Some("action"), "Play Now") => "立即播放",
        (Some("action"), "Add Next") => "下一首播放",
        (Some("action"), "Queue") => "加入队列",
        (Some("action"), "Shuffle") => "随机播放",
        (Some("action"), "Start Radio") => "开始 Roon Radio",
        (Some("action_list"), "Play Album") => "播放专辑",
        (Some("action_list"), "Play Artist") => "播放艺术家",
        (Some("action_list"), "Play Composer") => "播放作曲家",
        (Some("list"), group)
            if counts(subtitle).is_some_and(|(_, of)| of.starts_with("Result")) =>
        {
            match group {
                "Artists" => "艺术家",
                "Albums" => "专辑",
                "Composers" => "作曲家",
                "Tracks" => "歌曲",
                _ => return None,
            }
        }
        _ => return None,
    };
    Some(known.into())
}

/// `28 Albums` as a number and of what.
fn counts(text: &str) -> Option<(u32, &str)> {
    let (number, of) = text.split_once(' ')?;
    Some((number.parse().ok()?, of))
}

fn counted(text: &str) -> Option<String> {
    let (number, of) = counts(text)?;
    let of = match of {
        "Result" | "Results" => "项",
        "Album" | "Albums" => "张专辑",
        "Composition" | "Compositions" => "首作品",
        _ => return None,
    };
    Some(format!("{number} {of}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_a_list_to_load_or_the_end() {
        assert_eq!(
            answer(true, &json!({"action": "list", "list": {"level": 2}})),
            Ok(2)
        );
        assert_eq!(answer(true, &json!({"action": "none"})), Err(Heard::Done));
        assert_eq!(answer(false, &Value::Null), Err(Heard::Failed));
        let said = json!({"action": "message", "message": "no\n", "is_error": true});
        let (text, error) = ("no".into(), true);
        assert_eq!(answer(true, &said), Err(Heard::Said { text, error }));
    }

    #[test]
    fn a_list_is_read_with_whatever_is_missing() {
        let body = json!({
            "list": {"title": "Search", "level": 1, "count": 250, "subtitle": null},
            "items": [
                {"title": "Albums", "hint": "header", "item_key": "1:0"},
                {"title": "A", "subtitle": "B", "item_key": "1:1", "hint": "list"},
                {"title": "Play", "item_key": "1:2", "hint": "action"},
                {"title": "Search", "item_key": "1:3", "input_prompt": {"prompt": "x"}},
                {"item_key": "1:4", "hint": "something new"},
                7,
            ],
        });
        let page = page(&body, 100).unwrap();
        assert_eq!((page.title.as_str(), page.level), ("Search", 1));
        assert_eq!((page.loaded, page.count), (106, 250));
        let items = page.items.iter();
        let items: Vec<_> = items
            .map(|i| (i.title.as_str(), i.key.as_deref(), i.action))
            .collect();
        let expected = [
            ("Albums", None, false),
            ("A", Some("1:1"), false),
            ("Play", Some("1:2"), true),
            ("Search", None, false),
            ("", Some("1:4"), false),
        ];
        assert_eq!(items, expected);
        assert_eq!(super::page(&json!({}), 0), None);
    }

    #[test]
    fn only_what_surely_is_a_list_is_passed_through() {
        let only = |count, hint: Option<&str>| {
            let item = json!({"title": "A", "item_key": "k", "hint": hint});
            let body = json!({"list": {"count": count}, "items": [item]});
            page(&body, 0).unwrap().only().is_some()
        };
        assert!(only(1, Some("list")) && only(1, Some("action_list")));
        assert!(!only(2, Some("list")));
        assert!(!only(1, Some("action")) && !only(1, None) && !only(1, Some("new")));
    }

    #[test]
    fn the_servers_words_are_told_apart_from_names() {
        let read = |title: &str, subtitle: &str, hint: Option<&str>| {
            let item = json!({"title": title, "subtitle": subtitle, "hint": hint, "item_key": "k"});
            let page = page(&json!({"items": [item]}), 0).unwrap();
            let item = &page.items[0];
            (
                format!("{}/{}", item.title, item.subtitle),
                item.key.is_some(),
            )
        };
        let list = Some("list");
        assert_eq!(
            read("Tracks", "44 Results", list),
            ("歌曲/44 项".into(), true)
        );
        assert_eq!(
            read("Tracks", "Somebody", list),
            ("Tracks/Somebody".into(), true)
        );
        assert_eq!(
            read("Jay Chou", "1 Album", list),
            ("Jay Chou/1 张专辑".into(), true)
        );
        assert_eq!(
            read("Queue", "", Some("action")),
            ("加入队列/".into(), true)
        );
        assert_eq!(
            read("Queue", "", Some("action_list")),
            ("Queue/".into(), true)
        );
        assert_eq!(
            read("Play Album", "", Some("action_list")),
            ("播放专辑/".into(), true)
        );
        assert_eq!(read("No Results", "", None), ("没有找到/".into(), false));
        assert_eq!(
            read("No Results", "Somebody", None),
            ("No Results/Somebody".into(), true)
        );
        let two =
            json!([{"title": "No Results", "item_key": "a"}, {"title": "B", "item_key": "b"}]);
        let two = page(&json!({"items": two}), 0).unwrap();
        assert_eq!(
            (two.items[0].title.as_str(), two.items[0].key.is_some()),
            ("No Results", true)
        );
        // The first of two, of which the server gave only one for now.
        let one = json!([{"title": "No Results", "item_key": "a"}]);
        let one = page(&json!({"list": {"count": 2}, "items": one}), 0).unwrap();
        assert!(one.items[0].key.is_some());
        assert_eq!(
            read("99 Luftballons", "10 Years", list),
            ("99 Luftballons/10 Years".into(), true)
        );
    }
}
