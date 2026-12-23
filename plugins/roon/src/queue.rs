//! What a zone plays next.

use serde::Deserialize;
use serde_json::{json, Value};

use crate::zones::Lines;

/// Items that are asked for and shown. A queue may have thousands.
pub const MOST: usize = 100;

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Queued {
    #[serde(rename = "queue_item_id")]
    pub id: u64,
    #[serde(default)]
    pub length: Option<f64>,
    #[serde(rename = "image_key", default)]
    pub image: Option<String>,
    #[serde(rename = "three_line", default)]
    pub lines: Lines,
    /// The one the queue begins with, which is what plays.
    #[serde(skip)]
    pub first: bool,
}

pub fn subscribe(zone: &str, key: u64) -> Value {
    json!({"zone_or_output_id": zone, "max_item_count": MOST, "subscription_key": key})
}

/// The items of the first answer to the subscription, each once.
pub fn items(body: &Value) -> Vec<Queued> {
    let mut items: Vec<Queued> = Vec::new();
    let all = body["items"].as_array().into_iter().flatten();
    for (n, item) in all.enumerate() {
        if items.len() == MOST {
            break;
        }
        let Ok(mut item) = Queued::deserialize(item) else {
            continue;
        };
        if items.iter().any(|i| i.id == item.id) {
            continue;
        }
        item.lines = item.lines.cleaned();
        item.first = n == 0;
        items.push(item);
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_queue_is_read_with_whatever_is_missing() {
        let whole = json!({
            "queue_item_id": 7, "length": 189, "image_key": "k", "one_line": {"line1": "A - B"},
            "three_line": {"line1": "A\n", "line2": "B", "line3": ""},
        });
        let items = items(
            &json!({"items": [whole, {"queue_item_id": 7}, {"length": 1}, {"queue_item_id": 8}]}),
        );
        assert_eq!(items.len(), 2);
        assert_eq!(
            (items[0].id, items[0].length, items[0].image.as_deref()),
            (7, Some(189.0), Some("k"))
        );
        assert_eq!(items[0].lines.line1.as_deref(), Some("A"));
        assert_eq!(items[0].lines.line3, None);
        assert!(items[0].first && !items[1].first);
        // What plays does not read: the one after it is not it.
        let rest = super::items(&json!({"items": [{"length": 1}, {"queue_item_id": 8}]}));
        assert!(rest.len() == 1 && !rest[0].first);
        assert_eq!((items[1].id, &items[1].lines), (8, &Lines::default()));
        let many: Vec<Value> = (0..200).map(|n| json!({"queue_item_id": n})).collect();
        assert_eq!(super::items(&json!({"items": many})).len(), MOST);
        assert_eq!(super::items(&Value::Null), []);
    }
}
