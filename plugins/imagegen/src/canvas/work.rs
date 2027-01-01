//! One picture, on a thread of its own: it is asked for, waited for, asked for again where that costs nothing, and saved. What
//! is sent and what an answer means is [`crate::api`]'s.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use ft_plugin_guest::core::protocol::Header;
use lang::{trf, Text};

use super::book::{self, Book, Made};
use super::net::{Answer, Lost};
use super::paint::{Paint, Painted};
use super::rewrite::{self, Wish};
use crate::api::{self, Auth, Format, Lane, More, Params, Refusal};
use crate::chatgpt::{self, Session};
use crate::picture::{self, Origin};
use crate::wallet::Safe;
use crate::{name, MAX_AT_ONCE, MAX_GEMINI_BYTES, MAX_REFERENCES_BYTES};
use lang::Spoken;

/// How long an answer may take that is no picture.
const PATIENCE: Duration = Duration::from_secs(25);

/// What is said of one that was not asked for again.
pub const STOPPED: Text = Text::new("已停止，没有画", "Stopped. No image was created.");
/// What is said of one that found the sign-in over.
pub const SIGNED_OUT: Text = Text::new(
    "ChatGPT 登录已失效，重新登录后再试",
    "You’re no longer signed in to ChatGPT. Sign in again, then try again.",
);

type Post = dyn Fn(&str, &[Header], &[u8]) -> Result<Answer, Lost> + Send + Sync;

/// What it works with. A test has its own.
#[derive(Clone)]
pub struct Ways {
    pub post: Arc<Post>,
    pub safe: Safe,
    pub book: Book,
    /// Where pictures go for the person.
    pub downloads: Option<PathBuf>,
    /// How long a second lasts.
    pub second: Duration,
}

/// The better words for the pictures of one press, once somebody asked for them: the first that needs them does, while the
/// others wait. None within when none came.
pub type Words = Mutex<Option<Option<String>>>;

/// A picture that is asked for.
#[derive(Clone, Debug)]
pub struct Order {
    pub job: u64,
    pub prompt: String,
    pub lane: Lane,
    pub params: Params,
    /// Where the better words are, if there are to be any.
    pub words: Option<Arc<Words>>,
    pub clear: bool,
    pub paint: Option<Paint>,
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
    /// The words for it are said better.
    Words(u64),
    /// It is asked for, after any of those.
    Goes(u64),
    /// To be typed on OpenAI's page, for the sign-in with this number.
    Code(u64, String),
    /// That sign-in is over, and kept if there is one.
    Signed(u64, Result<(), Text>),
    /// The picture, or why there is none. It may be made, and not be where the person looks for it.
    Done(u64, Box<Result<(Made, Option<Spoken>), Spoken>>),
}

/// Makes the picture and tells of it.
pub fn run(ways: &Ways, order: &Order, tell: &dyn Fn(News)) {
    let done = draw(ways, order, tell);
    tell(News::Done(order.job, Box::new(done)));
}

fn draw(ways: &Ways, order: &Order, tell: &dyn Fn(News)) -> Result<(Made, Option<Spoken>), Spoken> {
    let lane = order.lane;
    let mut auth = ways.safe.load().auth(lane)?;
    let mut references = Vec::new();
    for name in &order.references {
        let bytes = fs::read(ways.book.picture(name)).map_err(|_| {
            Text::new(
                "有一张参考图不见了，换一张",
                "A reference image is missing. Use another one.",
            )
        })?;
        let format = Format::of(&bytes).ok_or(Text::new(
            "有一张参考图读不了，换一张",
            "A reference image can’t be read. Use another one.",
        ))?;
        references.push((format, bytes));
    }
    let together: usize = references.iter().map(|r| r.1.len()).sum();
    if lane == Lane::Gemini && together > MAX_GEMINI_BYTES {
        return Err(Text::new(
            "Gemini 一次最多收 14 MB 的参考图，少接一张或换个模型",
            "Gemini takes up to 14 MB of reference images at a time. Use fewer, or choose another model."
        ).into());
    }
    if together > MAX_REFERENCES_BYTES {
        return Err(Text::new(
            "参考图合计不能超过 20 MB，少接一张",
            "Reference images can be up to 20 MB in total. Use fewer.",
        )
        .into());
    }
    let mut params = order.params.clone();
    let (mut painted, mut mask) = (None, None);
    if let Some(paint) = &order.paint {
        if order.references.first() != Some(&paint.of) {
            return Err(Text::new(
                "涂的是另一张图：打开现在这张重新涂，或去掉涂抹",
                "The paint is on a different image. Open the current one and paint again, or remove the paint."
            ).into());
        }
        const LOST: Text = Text::new(
            "涂抹的地方用不了，重新涂一次",
            "The painted area can’t be used. Paint it again.",
        );
        let on = Painted::new(&references[0].1, &paint.strokes).ok_or(LOST)?;
        let sent = on
            .send(lane)
            .ok_or(Text::new(
                "这张图太细长，没法只改一处：裁短一点，或去掉涂抹",
                "This image is too long and narrow to change just one area. Crop it, or remove the paint."
            ))?;
        params.size = sent.size.unwrap_or_else(|| "auto".into());
        if lane == Lane::Gemini {
            params.size = "auto".into();
        }
        references[0] = (Format::Png, sent.picture);
        (painted, mask) = (Some(on), Some(sent.mask));
    }
    let mut renewed = false;
    let said = match &order.words {
        Some(words) => {
            tell(News::Words(order.job));
            // Somebody else's trouble with it is none of this one's.
            let mut words = words.lock().unwrap_or_else(PoisonError::into_inner);
            if words.is_none() {
                let wish = Wish {
                    pictures: references.len(),
                    painted: painted.is_some(),
                    clear: order.clear,
                };
                *words = Some(better(ways, &mut auth, &mut renewed, &order.prompt, wish)?);
            }
            words.clone().flatten()
        }
        None => None,
    };
    if order.words.is_some() {
        if order.stop.load(Ordering::Relaxed) {
            return Err(STOPPED.into());
        }
        tell(News::Goes(order.job));
    }
    let borrowed: Vec<(Format, &[u8])> = references.iter().map(|r| (r.0, &r.1[..])).collect();
    let more = More {
        clear: order.clear,
        mask: mask.as_ref().map(|m| (m.0, &m.1[..])),
    };
    let prompt = said.as_deref().unwrap_or(&order.prompt);
    let (url, body) = api::request(lane, prompt, &params, &borrowed, more);
    drop(references);

    let (mut retries, mut waited) = (0, 0);
    let paid = if lane == Lane::Account {
        Text::new("算进用量", "count toward your usage")
    } else {
        Text::new("计费", "be charged")
    };
    loop {
        let answer = match (ways.post)(url, &api::headers(&auth), &body) {
            Ok(answer) => answer,
            Err(Lost::Unsent) => {
                return Err(Spoken::of(|| {
                    trf!(
                        "连不上 {}，检查网络后再试",
                        "Couldn’t connect to {}. Check your internet connection, then try again.",
                        lane.service()
                    )
                }))
            }
            Err(Lost::Silent) => {
                return Err(Spoken::of(|| {
                    trf!(
                "{} 断开了，或等了 5 分钟没有回应；这一张可能已经{paid}",
                "{} disconnected, or didn’t respond within 5 minutes. This image may still {paid}.",
                lane.service()
            )
                }))
            }
            Err(Lost::TooLarge) => {
                return Err(Spoken::of(|| {
                    trf!(
                        "{} 的回应太大",
                        "The reply from {} was too large",
                        lane.service()
                    )
                }))
            }
        };
        if answer.status == 200 {
            let made = api::made(lane, &answer.body, chatgpt::sent_at(&answer.headers));
            let mut made = made.map_err(|why| why.0)?;
            let mut note = None;
            if let Some(painted) = painted {
                match painted.keep(&made.bytes) {
                    Some(bytes) => made.bytes = bytes,
                    // It is paid for, so it is shown for what it is.
                    None => {
                        note = Some(Text::new(
                            "画回来的比例和原图不同，没法只换涂过的地方，这张整张都变了",
                            "The new image has a different shape, so the whole image changed, not just the painted area."
                        ))
                    }
                }
            }
            let plain = order.words.is_some() && said.is_none() && rewrite::worth(&order.prompt);
            if note.is_none() && plain {
                note = Some(Text::new(
                    "这次没改写成，是照你的原话画的",
                    "The prompt couldn’t be improved this time, so your own words were used.",
                ));
            }
            let (made, trouble) = keep(ways, order, made, said)?;
            return Ok((made, trouble.or(note.map(Spoken::from))));
        }
        if answer.status == 401 && fresh(ways, &mut auth, &mut renewed)? {
            continue;
        }
        match api::refusal(lane, answer.status, &answer.headers, &answer.body) {
            Refusal::Failed { why, .. } => return Err(why),
            // Nothing was made, so nothing is paid twice.
            Refusal::Busy { hint } => {
                let wait = api::delay(retries + 1, waited, hint, order.place, MAX_AT_ONCE);
                let Some(wait) = wait else {
                    return Err(Spoken::of(|| {
                        trf!(
                        "{} 的每分钟上限满了，自动等也等不到；过几分钟再试，或一次少画几张",
                        "You’ve reached the per-minute limit of {}, and waiting didn’t help. Try again in a few minutes, or create fewer images at once.",
                        lane.service()
                    )
                    }));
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

/// After a 401: whether there is another sign-in to try with. There is one once at most.
fn fresh(ways: &Ways, auth: &mut Auth, renewed: &mut bool) -> Result<bool, Spoken> {
    let Auth::Account { access, account } = &*auth else {
        return Ok(false);
    };
    if *renewed {
        return Ok(false);
    }
    let session = renew(ways, access, account)?;
    *auth = Auth::Account {
        access: session.access,
        account: session.account,
    };
    *renewed = true;
    Ok(true)
}

/// The person's words, said better. None when nothing of use comes, and an error only when the picture would have the same.
fn better(
    ways: &Ways,
    auth: &mut Auth,
    renewed: &mut bool,
    prompt: &str,
    wish: Wish,
) -> Result<Option<String>, Spoken> {
    if !rewrite::worth(prompt) {
        return Ok(None);
    }
    loop {
        let asked = rewrite::ask(auth, prompt, wish);
        let Ok(answer) = patiently(ways, asked.url, asked.headers, asked.body) else {
            return Ok(None);
        };
        match answer.status {
            200 => return Ok(rewrite::read(auth.lane(), &answer.body)),
            401 if fresh(ways, auth, renewed)? => {}
            status => {
                eprintln!("the words were not said better: {status}");
                return Ok(None);
            }
        }
    }
}

/// Asks for something that comes soon or is left alone.
pub fn patiently(
    ways: &Ways,
    url: &'static str,
    headers: Vec<Header>,
    body: Vec<u8>,
) -> Result<Answer, Lost> {
    let (tell, hear) = channel();
    let post = ways.post.clone();
    std::thread::spawn(move || {
        let _ = tell.send(post(url, &headers, &body));
    });
    hear.recv_timeout(PATIENCE).unwrap_or(Err(Lost::Silent))
}

/// The sign-in ran out: the one there is now, which another picture may have renewed already, or a new one.
fn renew(ways: &Ways, access: &str, account: &str) -> Result<Session, Spoken> {
    const CHANGED: Text = Text::new(
        "ChatGPT 登录已经换过或退出，再试一次",
        "The ChatGPT sign-in was changed or removed. Try again.",
    );
    const LATER: Text = Text::new(
        "ChatGPT 登录过期了，续期没有成功；检查网络后再试",
        "Your ChatGPT sign-in expired and couldn’t be renewed. Check your internet connection, then try again."
    );
    let _one = ways.safe.renew();
    let wallet = ways.safe.load();
    let by_codex = wallet.by_codex();
    let old = wallet.account().ok_or(CHANGED)?.clone();
    if old.account != account {
        return Err(CHANGED.into());
    }
    if old.access != access {
        return Ok(old);
    }
    if by_codex {
        ways.safe.codex().renew();
        let new = ways.safe.codex().read();
        let new = new.filter(|new| new.account == account && new.access != access);
        return new.ok_or_else(|| {
            Text::new(
                "Codex 的登录过期了，没能续上：打开 Codex 看看要不要重新登录，或改用登录码、密钥",
                "The Codex sign-in expired and couldn’t be renewed. Open Codex to see if you need to sign in again, or use a sign-in code or an API key."
            ).into()
        });
    }
    let body = chatgpt::ask_renewal(&old);
    let answer = (ways.post)(chatgpt::TOKEN, &chatgpt::json_headers(), &body);
    let answer = answer.map_err(|_| LATER)?;
    let new = match answer.status {
        200 => Some(chatgpt::session(&answer.body, Some(&old)).ok_or(LATER)?),
        400 | 401 => None,
        _ => return Err(LATER.into()),
    };
    // Who signed out meanwhile stays signed out.
    let kept = ways.safe.change(|w| {
        let same = w.session.as_ref() == Some(&old);
        if same {
            w.session.clone_from(&new);
        }
        same
    });
    match kept {
        Ok(true) => {}
        Ok(false) => return Err(CHANGED.into()),
        // The one before is used up, so this picture goes on with the new one even if it is not kept.
        Err(why) => eprintln!("the new sign-in was not kept: {why}"),
    }
    new.ok_or_else(|| SIGNED_OUT.into())
}

fn keep(
    ways: &Ways,
    order: &Order,
    made: api::Made,
    better: Option<String>,
) -> Result<(Made, Option<Spoken>), Spoken> {
    let Some(format) = Format::of(&made.bytes) else {
        let who = order.lane.service();
        return Err(Spoken::of(|| {
            trf!(
                "{who} 送来的不是图片，这一张可能已经计费",
                "{who} sent something that isn’t an image. You may still be charged for it."
            )
        }));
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
                said.then(|| Text::new(
                    "图画好了，但没存进「下载」文件夹；在画布上右键可以另存",
                    "The image was created, but couldn’t be saved to the Downloads folder. To save it, right-click it on the canvas."
                ).into());
            let made = Made {
                file,
                size,
                recipe: order.recipe.clone(),
                origin,
                said: better,
                path,
            };
            Ok((made, said))
        }
        (Err(_), Some(path)) => Err(Spoken::of(|| {
            trf!(
                "图画好了，在 {}，但画布存不下它",
                "The image was created and is at {}, but couldn’t be saved to the canvas.",
                path.display()
            )
        })),
        (Err(_), None) => Err(Text::new(
            "图画好了，但存不下来：看看磁盘是不是满了",
            "The image was created, but couldn’t be saved. Check whether your disk is full.",
        )
        .into()),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::sync::Mutex;

    use serde_json::{json, Value};

    use crate::canvas::book::tests::png;
    use crate::canvas::graph::Draw;
    use crate::wallet::tests::{session, Folder};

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
        let safe = Safe::new(&folder.0);
        let kept = safe.change(|w| {
            w.key = "sk-12345678".into();
            w.session = Some(session(1));
        });
        kept.unwrap();
        let downloads = folder.0.join("downloads");
        fs::create_dir_all(&downloads).unwrap();
        Ways {
            post: Arc::new(post),
            safe,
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
            words: None,
            clear: false,
            paint: None,
            recipe: "r".into(),
            references,
            place: 0,
            stop: Arc::default(),
        }
    }

    type Done = Result<(Made, Option<Spoken>), Spoken>;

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
    fn a_sign_in_that_ran_out_is_renewed_once_and_kept() {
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
        let kept = ways.safe.load().session.unwrap();
        assert_eq!(
            (kept.access.as_str(), kept.refresh.as_str()),
            ("access-2", "refresh-2")
        );
    }

    /// What the subscription's text model answers.
    pub fn words(text: &str) -> Answer {
        let part = json!({"type": "output_text", "text": text});
        let response = json!({"output": [{"type": "message", "content": [part]}]});
        let event = json!({"type": "response.completed", "response": response});
        Answer {
            status: 200,
            headers: vec![],
            body: format!("data: {event}\n\n").into_bytes(),
        }
    }

    #[test]
    fn the_pictures_of_one_press_share_the_better_words() {
        let folder = Folder::new();
        let asked = Arc::new(Mutex::new(0));
        let count = asked.clone();
        let ways = ways(&folder, move |url, headers, body| {
            let body: Value = serde_json::from_slice(body).unwrap();
            // The sign-in ran out as well: the first to find that is the one for the words.
            if url == chatgpt::TOKEN {
                let new = chatgpt::tests::tokens("acc", "access-2", "refresh-2");
                return Ok(Answer {
                    status: 200,
                    headers: vec![],
                    body: new,
                });
            }
            if api::header(headers, "authorization") != Some("Bearer access-2") {
                return Ok(say(401, json!({})));
            }
            if url.ends_with("/responses") {
                *count.lock().unwrap() += 1;
                assert_eq!(body["input"][1]["content"][0]["text"], "猫");
                return Ok(words("一只橘猫，窗边"));
            }
            assert_eq!(body["prompt"], "一只橘猫，窗边");
            Ok(drawn(&png(3, 3, [5; 3])))
        });
        let order = Order {
            words: Some(Arc::default()),
            ..order(vec![])
        };
        std::thread::scope(|s| {
            let all: Vec<_> = (0..3).map(|_| s.spawn(|| go(&ways, &order).0)).collect();
            for one in all {
                let (made, said) = one.join().unwrap().unwrap();
                assert_eq!(made.said.as_deref(), Some("一只橘猫，窗边"));
                assert_eq!((made.origin.prompt.as_str(), said), ("猫", None));
            }
        });
        assert_eq!(*asked.lock().unwrap(), 1);
    }

    #[test]
    fn without_better_words_it_is_drawn_with_the_person_s() {
        let folder = Folder::new();
        let ways = ways(&folder, |url, _, body| {
            if url.ends_with("/responses") {
                return Ok(say(500, json!({})));
            }
            let body: Value = serde_json::from_slice(body).unwrap();
            assert_eq!(body["prompt"], "猫");
            Ok(drawn(&png(3, 3, [5; 3])))
        });
        let order = Order {
            words: Some(Arc::default()),
            ..order(vec![])
        };
        let (made, said) = go(&ways, &order).0.unwrap();
        assert_eq!(made.said, None);
        assert!(said.unwrap().contains("原话"));
    }

    #[test]
    fn what_is_not_painted_stays_and_paint_is_for_one_picture() {
        let folder = Folder::new();
        let ways = ways(&folder, |url, _, body| {
            if url.ends_with("/responses") {
                return Ok(say(500, json!({})));
            }
            let body: Value = serde_json::from_slice(body).unwrap();
            // The picture, and where on it.
            assert_eq!(body["images"].as_array().unwrap().len(), 2);
            assert!(body["prompt"].as_str().unwrap().contains("magenta"));
            assert_eq!(body["size"], "1152x576");
            assert_eq!(body["background"], "transparent");
            let wide = body["prompt"].as_str().unwrap().starts_with('猫');
            let size = if wide { (60, 30) } else { (30, 30) };
            Ok(drawn(&png(size.0, size.1, [250, 0, 0])))
        });
        let from = ways.book.put(&png(40, 20, [0, 0, 9])).unwrap();
        let stroke = crate::canvas::paint::Stroke {
            r: 0.1,
            points: vec![(0.25, 0.25)],
        };
        let order = Order {
            clear: true,
            paint: Some(Paint {
                of: from.clone(),
                strokes: vec![stroke],
            }),
            ..order(vec![from])
        };
        let (made, said) = go(&ways, &order).0.unwrap();
        assert_eq!((made.size, said), ((40, 20), None));
        let picture = image::open(ways.book.picture(&made.file)).unwrap();
        let picture = picture.into_rgb8();
        assert_eq!(picture.get_pixel(10, 10).0, [250, 0, 0]);
        assert_eq!(picture.get_pixel(30, 10).0, [0, 0, 9]);
        let other = Order {
            prompt: "狗".into(),
            ..order.clone()
        };
        let (made, said) = go(&ways, &other).0.unwrap();
        assert_eq!(made.size, (30, 30));
        assert!(said.unwrap().contains("整张"));
        // The rewriting fails, which is said with paint as well.
        let words = Order {
            words: Some(Arc::default()),
            ..order.clone()
        };
        let (made, said) = go(&ways, &words).0.unwrap();
        assert_eq!((made.size, made.said), ((40, 20), None));
        assert!(said.unwrap().contains("原话"));
        let mut old = order;
        old.paint.as_mut().unwrap().of = "old.png".into();
        assert!(go(&ways, &old).0.unwrap_err().contains("重新涂"));
    }

    #[test]
    fn codex_renews_its_own_sign_in() {
        use crate::codex::{tests::sign_in, Codex};
        let (folder, home) = (Folder::new(), Folder::new());
        sign_in(&home.0, "codex-1", "acc");
        let mut ways = ways(&folder, |url, headers, _| {
            assert_ne!(url, chatgpt::TOKEN, "that is for Codex to do");
            let new = api::header(headers, "authorization").unwrap() == "Bearer codex-2";
            Ok(if new {
                drawn(&png(3, 3, [5; 3]))
            } else {
                say(401, json!({}))
            })
        });
        let with = |ways: &mut Ways, codex| ways.safe = ways.safe.clone().with(codex);
        // It could not.
        with(&mut ways, Codex::of(Some(home.0.clone()), || ()));
        let why = go(&ways, &order(vec![])).0.unwrap_err();
        assert!(why.contains("打开 Codex"), "{why}");
        let own = home.0.clone();
        let renew = move || sign_in(&own, "codex-2", "acc");
        with(&mut ways, Codex::of(Some(home.0.clone()), renew));
        assert_eq!(go(&ways, &order(vec![])).0.unwrap().0.size, (3, 3));
        assert_eq!(ways.safe.load().session, Some(session(1)), "left alone");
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
        assert_eq!(ways.safe.load().session, None);
        assert!(go(&ways, &order(vec![]))
            .0
            .unwrap_err()
            .contains("还没登录"));
    }

    #[test]
    fn who_signs_out_while_it_is_renewed_stays_signed_out() {
        let folder = Folder::new();
        let there = Safe::new(&folder.0);
        let ways = ways(&folder, move |url, _, _| {
            if url != chatgpt::TOKEN {
                return Ok(say(401, json!({})));
            }
            there.change(|w| w.session = None).unwrap();
            let body = chatgpt::tests::tokens("acc", "access-2", "refresh-2");
            Ok(Answer {
                body,
                ..say(200, json!({}))
            })
        });
        let why = go(&ways, &order(vec![])).0.unwrap_err();
        assert!(why.contains("退出"), "{why}");
        assert_eq!(ways.safe.load().session, None);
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
        assert_eq!((&*done.unwrap_err(), news), (STOPPED.s(), 1));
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
