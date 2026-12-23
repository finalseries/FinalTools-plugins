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

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub title: String,
    pub subtitle: String,
    /// None for one that is only there to be read.
    pub key: Option<String>,
    /// It does something, and leads to no list.
    pub action: bool,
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

/// The body of a step's request. What is played plays in the zone of `output`.
pub fn step(step: &Step, output: &str) -> Value {
    let mut body = json!({
        "hierarchy": HIERARCHY, "multi_session_key": SESSION, "zone_or_output_id": output,
    });
    match step {
        Step::Search(text) => {
            body["input"] = json!(text);
            body["pop_all"] = json!(true);
        }
        Step::Open(key) => body["item_key"] = json!(key),
        Step::Back => body["pop_levels"] = json!(1),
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
        hint: Option<String>,
        input_prompt: Option<Value>,
    }
    let all = body["items"].as_array()?;
    let items = all.iter().filter_map(|item| {
        let told = Told::deserialize(item).ok()?;
        let hint = told.hint.as_deref();
        // One that asks for a text is another search, and this panel has its own field for that.
        let key = told
            .item_key
            .filter(|_| hint != Some("header") && told.input_prompt.is_none());
        Some(Item {
            title: clean(&told.title.unwrap_or_default()),
            subtitle: clean(&told.subtitle.unwrap_or_default()),
            key,
            action: hint == Some("action"),
        })
    });
    let list = &body["list"];
    let loaded = from + all.len();
    Some(Page {
        title: clean(list["title"].as_str().unwrap_or_default()),
        level: list["level"].as_u64().unwrap_or(0),
        count: list["count"].as_u64().map_or(loaded, |c| c as usize),
        loaded,
        items: items.collect(),
    })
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
}
