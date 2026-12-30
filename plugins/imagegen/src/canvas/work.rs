//! One picture, on a thread of its own: it is asked for, waited for, asked for again where that costs nothing, and saved. What
//! is sent and what an answer means is the panel's ([`crate::api`]).

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use ft_plugin_guest::core::protocol::Header;

use super::book::{self, Book, Made};
use super::net::{Answer, Lost};
use crate::api::{self, Auth, Format, Lane, Params, Refusal};
use crate::chatgpt::{self, Session};
use crate::picture::{self, Origin};
use crate::shared::Shared;
use crate::{name, MAX_AT_ONCE, MAX_GEMINI_BYTES, MAX_REFERENCES_BYTES};

/// How long the other process may take to renew the sign-in.
const RENEWAL: Duration = Duration::from_secs(60);

/// What is said of one that was not asked for again.
pub const STOPPED: &str = "已停止，没有画";

type Post = dyn Fn(&str, &[Header], &[u8]) -> Result<Answer, Lost> + Send + Sync;

/// What it works with. A test has its own.
#[derive(Clone)]
pub struct Ways {
    pub post: Arc<Post>,
    pub shared: Shared,
    pub book: Book,
    /// Where pictures go for the person.
    pub downloads: Option<PathBuf>,
    /// How long a second lasts.
    pub second: Duration,
}

/// A picture that is asked for.
#[derive(Clone, Debug)]
pub struct Order {
    pub job: u64,
    pub prompt: String,
    pub lane: Lane,
    pub params: Params,
    pub recipe: String,
    /// By their names among the copies, the one that is changed first.
    pub references: Vec<String>,
    /// How many others are on their way.
    pub place: usize,
    /// It is not asked for again when this is set.
    pub stop: Arc<AtomicBool>,
}

/// What the window hears of it.
#[derive(Debug)]
pub enum News {
    /// There is a limit for each minute: it is asked for again in so many seconds.
    Waits(u64, u32),
    /// It goes on after that.
    Goes(u64),
    /// The picture, or why there is none. It may be made, and not be where the person looks for it.
    Done(u64, Box<Result<(Made, Option<String>), String>>),
}

/// Makes the picture and tells of it.
pub fn run(ways: &Ways, order: &Order, tell: &dyn Fn(News)) {
    let done = draw(ways, order, tell);
    tell(News::Done(order.job, Box::new(done)));
}

fn draw(ways: &Ways, order: &Order, tell: &dyn Fn(News)) -> Result<(Made, Option<String>), String> {
    let lane = order.lane;
    let handed = ways.shared.load().unwrap_or_default();
    let mut auth = handed.auth(lane)?;
    let mut references = Vec::new();
    for name in &order.references {
        let bytes = fs::read(ways.book.picture(name)).map_err(|_| "有一张参考图不见了，换一张")?;
        let format = Format::of(&bytes).ok_or("有一张参考图读不了，换一张")?;
        references.push((format, bytes));
    }
    let together: usize = references.iter().map(|r| r.1.len()).sum();
    if lane == Lane::Gemini && together > MAX_GEMINI_BYTES {
        return Err("Gemini 一次最多收 14 MB 的参考图，少接一张或换个模型".into());
    }
    if together > MAX_REFERENCES_BYTES {
        return Err("参考图合计不能超过 20 MB，少接一张".into());
    }
    let borrowed: Vec<(Format, &[u8])> = references.iter().map(|r| (r.0, &r.1[..])).collect();
    let (url, body) = api::request(lane, &order.prompt, &order.params, &borrowed);
    drop(references);

    let (mut retries, mut waited, mut renewed) = (0, 0, false);
    let paid = if lane == Lane::Account {
        "算进用量"
    } else {
        "计费"
    };
    loop {
        let answer = match (ways.post)(url, &api::headers(&auth), &body) {
            Ok(answer) => answer,
            Err(Lost::Unsent) => return Err(format!("连不上 {}，检查网络后再试", lane.service())),
            Err(Lost::Silent) => {
                return Err(format!(
                    "{} 断开了，或等了 5 分钟没有回应；这一张可能已经{paid}",
                    lane.service()
                ))
            }
            Err(Lost::TooLarge) => return Err(format!("{} 的回应太大", lane.service())),
        };
        if answer.status == 200 {
            let made = api::made(lane, &answer.body, chatgpt::sent_at(&answer.headers));
            return keep(ways, order, made.map_err(|why| why.0)?);
        }
        if answer.status == 401 && !renewed {
            if let Auth::Account { access, account } = &auth {
                let session = renew(ways, access, account)?;
                auth = Auth::Account {
                    access: session.access,
                    account: session.account,
                };
                renewed = true;
                continue;
            }
        }
        match api::refusal(lane, answer.status, &answer.headers, &answer.body) {
            Refusal::Failed { why, .. } => return Err(why),
            // Nothing was made, so nothing is paid twice.
            Refusal::Busy { hint } => {
                let wait = api::delay(retries + 1, waited, hint, order.place, MAX_AT_ONCE);
                let Some(wait) = wait else {
                    return Err(format!(
                        "{} 的每分钟上限满了，自动等也等不到；过几分钟再试，或一次少画几张",
                        lane.service()
                    ));
                };
                (retries, waited) = (retries + 1, waited + wait);
                tell(News::Waits(order.job, wait));
                // Looked at after each rest, so also after the last one: what was stopped is not sent again.
                for _ in 0..wait * 4 {
                    std::thread::sleep(ways.second / 4);
                    if order.stop.load(Ordering::Relaxed) {
                        return Err(STOPPED.into());
                    }
                }
                tell(News::Goes(order.job));
            }
        }
    }
}

/// The sign-in ran out: the one there is now, which the panel or another picture may have renewed already, or a new one.
fn renew(ways: &Ways, access: &str, account: &str) -> Result<Session, String> {
    const CHANGED: &str = "ChatGPT 登录已经换过或退出，再试一次";
    const LATER: &str = "ChatGPT 登录过期了，续期没有成功；检查网络后再试";
    let lock = ways.shared.lock(RENEWAL).ok_or(LATER)?;
    let mut handed = ways.shared.load().ok_or(LATER)?;
    let session = handed.session.clone().ok_or(CHANGED)?;
    if session.account != account {
        return Err(CHANGED.into());
    }
    if session.access != access {
        return Ok(session);
    }
    let body = chatgpt::ask_renewal(&session);
    let answer = (ways.post)(chatgpt::TOKEN, &chatgpt::json_headers(), &body);
    let answer = answer.map_err(|_| LATER)?;
    let new = match answer.status {
        200 => Some(chatgpt::session(&answer.body, Some(&session)).ok_or(LATER)?),
        400 | 401 => None,
        _ => return Err(LATER.into()),
    };
    handed.sign(new.clone(), true);
    // The one before is used up, so this picture goes on with the new one even if it is not kept.
    if ways.shared.write(&lock, &handed).is_none() {
        eprintln!("the new sign-in was not kept");
    }
    new.ok_or_else(|| "ChatGPT 登录已失效，在 AI 生图面板里重新登录后再试".into())
}

fn keep(ways: &Ways, order: &Order, made: api::Made) -> Result<(Made, Option<String>), String> {
    let Some(format) = Format::of(&made.bytes) else {
        let who = order.lane.service();
        return Err(format!("{who} 送来的不是图片，这一张可能已经计费"));
    };
    let origin = Origin {
        prompt: order.prompt.clone(),
        model: order.params.model.clone(),
        size: order.params.size.clone(),
        quality: order.params.quality.clone(),
        created: made.created,
    };
    let bytes = match format {
        Format::Webp => made.bytes,
        Format::Png | Format::Jpeg => picture::with_origin(made.bytes, &origin),
    };
    let size = book::usable(&bytes).unwrap_or((1, 1));
    // It is paid for: whichever of the two can be written is.
    let path = ways.downloads.as_ref().and_then(|folder| {
        let end = format.extension();
        let shape = Some(size).filter(|s| *s != (1, 1));
        let name = name::file_name(&origin.model, shape, origin.created, &origin.prompt, end);
        book::give(folder, &name, &bytes).ok()
    });
    match (ways.book.put(&bytes), path) {
        (Ok(file), path) => {
            let said = path.is_none();
            let said =
                said.then(|| "图画好了，但没存进「下载」文件夹；在画布上右键可以另存".into());
            let made = Made {
                file,
                size,
                recipe: order.recipe.clone(),
                origin,
                path,
            };
            Ok((made, said))
        }
        (Err(_), Some(path)) => Err(format!("图画好了，在 {}，但画布存不下它", path.display())),
        (Err(_), None) => Err("图画好了，但存不下来：看看磁盘是不是满了".into()),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::sync::Mutex;

    use serde_json::{json, Value};

    use crate::canvas::book::tests::png;
    use crate::canvas::graph::Draw;
    use crate::shared::tests::{session, Folder};
    use crate::shared::Handed;

    /// An answer as OpenAI's with this picture in it.
    pub fn drawn(bytes: &[u8]) -> Answer {
        let mut data = String::new();
        crate::base64::encode_into(bytes, &mut data);
        say(
            200,
            json!({"created": 1_797_897_600, "data": [{"b64_json": data}]}),
        )
    }

    pub fn say(status: u16, body: Value) -> Answer {
        Answer {
            status,
            headers: Vec::new(),
            body: body.to_string().into_bytes(),
        }
    }

    pub fn ways(
        folder: &Folder,
        post: impl Fn(&str, &[Header], &[u8]) -> Result<Answer, Lost> + Send + Sync + 'static,
    ) -> Ways {
        let shared = Shared::new(&folder.0).unwrap();
        let mut handed = Handed {
            key: "sk-12345678".into(),
            ..Handed::default()
        };
        handed.sign(Some(session(1)), false);
        shared
            .write(&shared.lock(Duration::ZERO).unwrap(), &handed)
            .unwrap();
        let downloads = folder.0.join("downloads");
        fs::create_dir_all(&downloads).unwrap();
        Ways {
            post: Arc::new(post),
            shared,
            book: Book::new(&folder.0),
            downloads: Some(downloads),
            second: Duration::ZERO,
        }
    }

    fn order(references: Vec<String>) -> Order {
        let draw = Draw::default();
        Order {
            job: 7,
            prompt: "猫".into(),
            lane: draw.lane,
            params: draw.params(),
            recipe: "r".into(),
            references,
            place: 0,
            stop: Arc::default(),
        }
    }

    type Done = Result<(Made, Option<String>), String>;

    fn go(ways: &Ways, order: &Order) -> (Done, usize) {
        let all = Mutex::new(Vec::new());
        run(ways, order, &|news| all.lock().unwrap().push(news));
        let mut all = all.into_inner().unwrap();
        let Some(News::Done(7, done)) = all.pop() else {
            panic!("it is not done")
        };
        (*done, all.len())
    }

    #[test]
    fn a_picture_is_asked_for_and_saved_twice() {
        let folder = Folder::new();
        let ways = ways(&folder, |url, headers, body| {
            assert!(url.ends_with("/images/edits"), "{url}");
            assert_eq!(
                api::header(headers, "authorization"),
                Some("Bearer access-1")
            );
            let body: Value = serde_json::from_slice(body).unwrap();
            assert_eq!(body["images"].as_array().unwrap().len(), 1);
            Ok(drawn(&png(30, 20, [200, 10, 10])))
        });
        let from = ways.book.put(&png(2, 2, [0; 3])).unwrap();
        let (done, waits) = go(&ways, &order(vec![from]));
        let (made, said) = done.unwrap();
        assert_eq!((waits, said, made.size), (0, None, (30, 20)));
        assert_eq!(made.recipe, "r");
        let path = made.path.unwrap();
        assert_eq!(path.file_name().unwrap(), "gpt-image-2_3x2_20261222_猫.png");
        let bytes = fs::read(&path).unwrap();
        assert_eq!(bytes, fs::read(ways.book.picture(&made.file)).unwrap());
        assert_eq!(picture::origin(&bytes).unwrap().prompt, "猫");
        let (done, _) = go(&ways, &order(vec!["gone.png".into()]));
        assert!(done.unwrap_err().contains("不见了"));
    }

    #[test]
    fn a_sign_in_that_ran_out_is_renewed_once_and_kept_for_the_panel() {
        let folder = Folder::new();
        let asked = Arc::new(Mutex::new(0));
        let count = asked.clone();
        let ways = ways(&folder, move |url, headers, body| {
            if url == chatgpt::TOKEN {
                *count.lock().unwrap() += 1;
                let body: Value = serde_json::from_slice(body).unwrap();
                assert_eq!(body["refresh_token"], "refresh-1");
                let new = chatgpt::tests::tokens("acc", "access-2", "refresh-2");
                return Ok(Answer {
                    status: 200,
                    headers: vec![],
                    body: new,
                });
            }
            match api::header(headers, "authorization") {
                Some("Bearer access-2") => Ok(drawn(&png(3, 3, [5; 3]))),
                _ => Ok(say(401, json!({}))),
            }
        });
        // Several at the same time: a token is good for one renewal only.
        std::thread::scope(|s| {
            let all: Vec<_> = (0..4)
                .map(|_| s.spawn(|| go(&ways, &order(vec![])).0))
                .collect();
            for one in all {
                one.join().unwrap().unwrap();
            }
        });
        assert_eq!(*asked.lock().unwrap(), 1);
        let kept = ways.shared.load().unwrap().session.unwrap();
        assert_eq!(
            (kept.access.as_str(), kept.refresh.as_str()),
            ("access-2", "refresh-2")
        );
        assert!(
            ways.shared.load().unwrap().follows(&session(1)),
            "the panel is to take it"
        );
    }

    #[test]
    fn a_dead_sign_in_is_not_tried_again() {
        let folder = Folder::new();
        let ways = ways(&folder, |url, _, _| {
            Ok(say(
                if url == chatgpt::TOKEN { 400 } else { 401 },
                json!({}),
            ))
        });
        assert!(go(&ways, &order(vec![]))
            .0
            .unwrap_err()
            .contains("重新登录"));
        assert_eq!(ways.shared.load().unwrap().session, None);
        assert!(go(&ways, &order(vec![]))
            .0
            .unwrap_err()
            .contains("还没登录"));
    }

    #[test]
    fn a_limit_for_a_minute_is_waited_for_and_no_other_failure_is() {
        let folder = Folder::new();
        let asked = Mutex::new(0);
        let ways = ways(&folder, move |_, _, body| {
            let body: Value = serde_json::from_slice(body).unwrap();
            let mut asked = asked.lock().unwrap();
            *asked += 1;
            if body["prompt"] == "挂" {
                return Err(Lost::Silent);
            }
            if *asked > 2 {
                return Ok(drawn(&png(3, 3, [5; 3])));
            }
            let error = json!({"message": "Rate limit reached, try again in 2s", "code": "rate_limit_exceeded"});
            Ok(say(429, json!({ "error": error })))
        });
        let (done, news) = go(&ways, &order(vec![]));
        done.unwrap();
        assert_eq!(news, 4, "it said twice that it waits and that it goes on");
        let lost = Order {
            prompt: "挂".into(),
            ..order(vec![])
        };
        let (done, news) = go(&ways, &lost);
        assert!(done.unwrap_err().contains("可能已经算进用量"));
        assert_eq!(news, 0);
    }

    #[test]
    fn what_waits_can_be_stopped() {
        let folder = Folder::new();
        let ways = ways(&folder, |_, _, _| {
            let error = json!({"message": "Rate limit reached, try again in 2s", "code": "rate_limit_exceeded"});
            Ok(say(429, json!({ "error": error })))
        });
        let order = order(vec![]);
        order.stop.store(true, Ordering::Relaxed);
        let (done, news) = go(&ways, &order);
        assert_eq!((done.unwrap_err().as_str(), news), (STOPPED, 1));
    }

    #[test]
    fn a_picture_that_was_paid_for_is_kept_where_it_can_be() {
        let folder = Folder::new();
        let mut ways = ways(&folder, |_, _, _| Ok(drawn(&png(3, 3, [5; 3]))));
        ways.downloads = None;
        let (made, said) = go(&ways, &order(vec![])).0.unwrap();
        assert!(ways.book.picture(&made.file).exists());
        assert!(said.unwrap().contains("没存进"));
        ways.downloads = Some(folder.0.join("downloads"));
        fs::remove_dir_all(folder.0.join("canvas")).unwrap();
        let why = go(&ways, &order(vec![])).0.unwrap_err();
        assert!(why.contains("downloads"), "{why}");
    }
}
