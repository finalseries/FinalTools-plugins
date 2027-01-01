//! What is asked of the server's browser and what it answers. An item's key is good for as long as the list it came with.

use lang::trf;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::zones::clean;

pub const SERVICE: &str = "com.roonlabs.browse:1";
const HIERARCHY: &str = "search";
/// Items asked for at once.
pub const PART: usize = 100;

/// What music can be found as, in the order it is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Track,
    Album,
    Artist,
    Composer,
    Work,
    Playlist,
    /// Of music, as YouTube has them.
    Video,
    /// What the server does not say, or says in a way that is not known here.
    Other,
}

impl Kind {
    /// A list of all that was found of it.
    fn of(title: &str) -> Kind {
        match title {
            "Tracks" => Kind::Track,
            "Albums" => Kind::Album,
            "Artists" => Kind::Artist,
            "Composers" => Kind::Composer,
            "Works" | "Compositions" => Kind::Work,
            "Playlists" => Kind::Playlist,
            "Videos" => Kind::Video,
            _ => Kind::Other,
        }
    }
}

/// What can be done with music.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Now,
    Next,
    Queue,
    Shuffle,
    Radio,
    /// To have a heart, or none any more, and not to be offered any more, or again. Only YouTube has these, which a server
    /// cannot do.
    Love,
    Unlove,
    Never,
    Allow,
    /// To be added to a list of the person's own, which is asked for next. Only YouTube has it too.
    Save,
}

/// A list and as much of it as came.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    /// How many there are, and those that came. One that does not read is left out.
    pub count: usize,
    pub items: Vec<Item>,
    /// Where the next part starts. The server may give fewer than it was asked for. None at the end, or when nothing came.
    pub next: Option<usize>,
}

impl Page {
    /// The one thing there is to open, if this list is no more than a step on the way to it: a song leads to a list of
    /// itself, and that one to what can be done with it.
    pub fn only(&self) -> Option<&Item> {
        match self.items.as_slice() {
            [item] if self.count == 1 && (item.list || item.acts) => Some(item),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Its place in the list, and what the server calls it.
    pub place: usize,
    pub title: String,
    pub subtitle: String,
    /// None for one that is only there to be read.
    pub key: Option<String>,
    pub image: Option<String>,
    /// It leads to a list and does nothing else. The server may leave open which of the two it is.
    pub list: bool,
    /// It leads to what can be done with it.
    pub acts: bool,
    /// It leads to all that was found of a kind.
    pub group: Option<Kind>,
    /// It leads to what can be done with all of the list it is in.
    pub whole: bool,
    /// It does something at once, which may be nothing that is known here.
    pub does: bool,
    pub act: Option<Act>,
    /// The heading it is under, where YouTube's list has some. A server has none.
    pub under: Option<String>,
    /// Why it is offered, where it is one that may be liked.
    pub why: Option<String>,
    /// What it is known by whatever it is called, where YouTube's list says. A server does not.
    pub same: Option<String>,
}

/// What became of a request that is a step.
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    /// The list at this level is there to load.
    List(u64),
    /// It is done.
    Done,
    Said {
        text: String,
        error: bool,
    },
}

pub fn answer(body: &Value) -> Answer {
    match body["action"].as_str() {
        Some("list") => Answer::List(body["list"]["level"].as_u64().unwrap_or(0)),
        Some("message") => Answer::Said {
            text: clean(body["message"].as_str().unwrap_or_default()),
            error: body["is_error"] == true,
        },
        _ => Answer::Done,
    }
}

/// The bodies of the requests. The server keeps a place, a list and those it was reached through, for each `session`. What
/// is played plays in the zone of `output`.
pub fn search(session: &str, output: &str, text: &str) -> Value {
    json!({
        "hierarchy": HIERARCHY, "multi_session_key": session, "zone_or_output_id": output,
        "input": text, "pop_all": true,
    })
}

pub fn open(session: &str, output: &str, key: &str) -> Value {
    json!({
        "hierarchy": HIERARCHY, "multi_session_key": session, "zone_or_output_id": output, "item_key": key,
    })
}

pub fn back(session: &str, output: &str, levels: u64) -> Value {
    json!({
        "hierarchy": HIERARCHY, "multi_session_key": session, "zone_or_output_id": output, "pop_levels": levels,
    })
}

pub fn load(session: &str, level: u64, from: usize, count: usize) -> Value {
    json!({
        "hierarchy": HIERARCHY, "multi_session_key": session, "level": level, "offset": from, "count": count,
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
        under: Option<String>,
        why: Option<String>,
        same: Option<String>,
    }
    let all = body["items"].as_array()?;
    let count = body["list"]["count"].as_u64();
    let count = count.map_or(from + all.len(), |c| c as usize);
    let items = all.iter().enumerate().filter_map(|(n, item)| {
        let told = Told::deserialize(item).ok()?;
        let hint = told.hint.as_deref();
        let title = clean(&told.title.unwrap_or_default());
        let subtitle = clean(&told.subtitle.unwrap_or_default());
        // How the server says that there is nothing. A song of that name comes with more.
        let alone = from + all.len() == 1 && count == 1 && subtitle.is_empty() && hint.is_none();
        if alone && title == "No Results" {
            return None;
        }
        // One that asks for a text is another search, and the window has its own field for that.
        let key = told
            .item_key
            .filter(|_| hint != Some("header") && told.input_prompt.is_none());
        let results = counts(&subtitle).is_some_and(|(_, of)| of.starts_with("Result"));
        let act = match title.as_str() {
            "Play Now" => Some(Act::Now),
            "Add Next" => Some(Act::Next),
            "Queue" => Some(Act::Queue),
            "Shuffle" => Some(Act::Shuffle),
            "Start Radio" => Some(Act::Radio),
            "Love" => Some(Act::Love),
            "Unlove" => Some(Act::Unlove),
            "Never Offer" => Some(Act::Never),
            "Offer Again" => Some(Act::Allow),
            "Save To" => Some(Act::Save),
            _ => None,
        };
        const WHOLE: [&str; 6] = [
            "Album",
            "Artist",
            "Composer",
            "Composition",
            "Playlist",
            "Work",
        ];
        let whole = title
            .strip_prefix("Play ")
            .is_some_and(|w| WHOLE.contains(&w));
        let (list, acts) = (hint == Some("list"), hint == Some("action_list"));
        Some(Item {
            place: from + n,
            key,
            image: told.image_key,
            list,
            acts,
            group: (list && results).then(|| Kind::of(&title)),
            whole: acts && whole && subtitle.is_empty(),
            does: hint == Some("action"),
            act: act.filter(|_| hint == Some("action")),
            under: told.under,
            why: told.why,
            same: told.same,
            title,
            subtitle,
        })
    });
    let next = from + all.len();
    Some(Page {
        count,
        items: items.collect(),
        next: (next > from && next < count).then_some(next),
    })
}

/// `28 Albums` as a number and of what.
fn counts(text: &str) -> Option<(u32, &str)> {
    let (number, of) = text.split_once(' ')?;
    Some((number.parse().ok()?, of))
}

/// The server's own words for how much there is, which are English whatever language Roon has. Names are left as they are.
pub fn counted(text: &str) -> Option<String> {
    let (number, of) = counts(text)?;
    let count = |one, many| lang::count(number, one, many);
    Some(match of {
        "Album" | "Albums" => trf!(zh: ("{number} 张专辑"), en: ("{}", count("album", "albums"))),
        "Composition" | "Compositions" => {
            trf!(zh: ("{number} 首作品"), en: ("{}", count("composition", "compositions")))
        }
        "Track" | "Tracks" => trf!(zh: ("{number} 首"), en: ("{}", count("song", "songs"))),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_a_list_to_load_or_the_end() {
        let list = json!({"action": "list", "list": {"level": 2}});
        assert_eq!(answer(&list), Answer::List(2));
        assert_eq!(answer(&json!({"action": "none"})), Answer::Done);
        assert_eq!(answer(&Value::Null), Answer::Done);
        let said = json!({"action": "message", "message": "no\n", "is_error": true});
        let (text, error) = ("no".into(), true);
        assert_eq!(answer(&said), Answer::Said { text, error });
    }

    #[test]
    fn a_list_is_read_with_whatever_is_missing() {
        let body = json!({
            "list": {"title": "Search", "level": 1, "count": 250, "subtitle": null},
            "items": [
                {"title": "Albums", "hint": "header", "item_key": "1:0"},
                {"title": "A", "subtitle": "B", "item_key": "1:1", "hint": "list"},
                7,
                {"title": "Search", "item_key": "1:3", "input_prompt": {"prompt": "x"}},
                {"item_key": "1:4", "hint": "something new"},
            ],
        });
        let page = page(&body, 100).unwrap();
        // All that came count, also what does not read.
        assert_eq!((page.count, page.next), (250, Some(105)));
        let items = page.items.iter();
        let items: Vec<_> = items
            .map(|i| (i.place, i.title.as_str(), i.key.as_deref()))
            .collect();
        let expected = [
            (100, "Albums", None),
            (101, "A", Some("1:1")),
            (103, "Search", None),
            (104, "", Some("1:4")),
        ];
        assert_eq!(items, expected);
        assert_eq!(super::page(&json!({}), 0), None);
        let next = |count, items: Value, from| {
            let body = json!({"list": {"count": count}, "items": items});
            super::page(&body, from).unwrap().next
        };
        assert_eq!(next(3, json!([{}, {}]), 1), None);
        assert_eq!(next(3, json!([]), 1), None, "it would never end");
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
            page.items.into_iter().next()
        };
        let (list, acts) = (Some("list"), Some("action_list"));
        let group = |title, subtitle, hint| read(title, subtitle, hint).unwrap().group;
        assert_eq!(group("Tracks", "44 Results", list), Some(Kind::Track));
        assert_eq!(group("Labels", "1 Result", list), Some(Kind::Other));
        assert_eq!(group("Tracks", "Somebody", list), None);
        let act = |hint| read("Queue", "", hint).unwrap().act;
        assert_eq!((act(Some("action")), act(acts)), (Some(Act::Queue), None));
        let does = |hint| read("Something New", "", hint).unwrap().does;
        assert!(does(Some("action")) && !does(acts) && !does(None));
        let whole = |title, subtitle| read(title, subtitle, acts).unwrap().whole;
        assert!(whole("Play Album", "") && !whole("Play Album", "Somebody"));
        assert!(!whole("Play Dead", ""));
        assert_eq!(read("No Results", "", None), None);
        assert!(read("No Results", "Somebody", None).is_some());
        // The first of two, of which the server gave only one for now.
        let one = json!([{"title": "No Results", "item_key": "a"}]);
        let one = page(&json!({"list": {"count": 2}, "items": one}), 0).unwrap();
        assert!(one.items[0].key.is_some());
        assert_eq!(counted("1 Album").unwrap(), "1 张专辑");
        assert_eq!(counted("10 Years"), None);
        assert_eq!(counted("Somebody"), None);
    }

    #[test]
    fn how_much_there_is_is_told_in_english_too() {
        let all = [
            "1 Album",
            "12 Albums",
            "1 Composition",
            "1 Track",
            "1200 Tracks",
        ];
        let told = lang::with(lang::Lang::En, || all.map(|text| counted(text).unwrap()));
        assert_eq!(
            told,
            [
                "1 album",
                "12 albums",
                "1 composition",
                "1 song",
                "1,200 songs"
            ]
        );
    }
}
