//! Signing in to ChatGPT, on a thread of its own: a code is asked for, the person types it on OpenAI's page, and OpenAI is
//! asked again and again whether they did. What is sent and what an answer means is [`crate::chatgpt`]'s.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use lang::Text;

use super::net::Lost;
use super::work::{patiently, News, Ways};
use crate::chatgpt::{self, Device, Poll, Session};

/// The person changed their mind. Nobody is told.
pub const LEFT: Text = Text::same("");

/// How far one is.
#[derive(Default)]
pub enum SignIn {
    #[default]
    Idle,
    /// The code comes, or was typed in the browser.
    Goes {
        number: u64,
        stop: Arc<AtomicBool>,
        code: Option<String>,
    },
    Failed(Text),
}

impl SignIn {
    /// Another one, in place of the one that goes on. `tell` hears of it under this number, and it is kept by then.
    pub fn begin(&mut self, number: u64, ways: &Ways, tell: impl Fn(News) + Send + 'static) {
        self.stop();
        let stop = Arc::new(AtomicBool::new(false));
        *self = SignIn::Goes {
            number,
            stop: stop.clone(),
            code: None,
        };
        let ways = ways.clone();
        std::thread::spawn(move || {
            let code = |code| tell(News::Code(number, code));
            let done = run(&ways, &stop, code).and_then(|session| {
                // Where there is Codex's as well, this one was made to be used instead.
                let own = ways.safe.load().codex.is_some();
                let kept = ways
                    .safe
                    .change(|w| (w.session, w.own) = (Some(session), own));
                kept.map_err(|_| {
                    Text::new(
                        "登录了，但没存下来：看看磁盘是不是满了",
                        "Signed in, but this couldn’t be saved. Check whether your disk is full.",
                    )
                })
            });
            tell(News::Signed(number, done));
        });
    }

    pub fn stop(&mut self) {
        if let SignIn::Goes { stop, .. } = std::mem::take(self) {
            stop.store(true, Ordering::Relaxed);
        }
    }

    pub fn code_came(&mut self, of: u64, came: String) {
        match self {
            SignIn::Goes { number, code, .. } if *number == of => *code = Some(came),
            _ => {}
        }
    }

    /// Whether it was this one that is over, and not one that was given up.
    pub fn over(&mut self, of: u64, done: Result<(), Text>) -> bool {
        if !matches!(self, SignIn::Goes { number, .. } if *number == of) {
            return false;
        }
        *self = done.map_or_else(SignIn::Failed, |()| SignIn::Idle);
        true
    }
}

/// Gives the sign-in, or why there is none. `code` is told what to type.
pub fn run(ways: &Ways, stop: &AtomicBool, code: impl FnOnce(String)) -> Result<Session, Text> {
    const NO_CODE: Text = Text::new(
        "OpenAI 没有给登录码，过一会儿再试；一直这样，就等插件更新，或改用密钥",
        "OpenAI didn’t provide a sign-in code. Try again later. If this keeps happening, wait for an update to this extension, or use an API key."
    );
    let asked = patiently(
        ways,
        chatgpt::USER_CODE,
        chatgpt::json_headers(),
        chatgpt::ask_code(),
    );
    let device = match asked {
        Err(Lost::TooLarge) => return Err(NO_CODE),
        Err(_) => return Err(Text::new(
            "连不上 OpenAI，检查网络后再试",
            "Couldn’t connect to OpenAI. Check your internet connection, then try again."
        )),
        Ok(a) if a.status == 404 => {
            return Err(
                Text::new(
                    "OpenAI 没有给登录码：在 ChatGPT 的「设置 → 安全」里打开设备码登录，再试一次",
                    "OpenAI didn’t provide a sign-in code. In ChatGPT, go to Settings → Security and turn on device code sign-in, then try again."
                ),
            )
        }
        Ok(a) if a.status == 200 => chatgpt::device(&a.body).ok_or(NO_CODE)?,
        Ok(_) => return Err(NO_CODE),
    };
    if stop.load(Ordering::Relaxed) {
        return Err(LEFT);
    }
    code(device.code.clone());
    let form = typed(ways, stop, &device)?;
    let answer = patiently(ways, chatgpt::TOKEN, chatgpt::form_headers(), form).ok();
    let session = answer
        .filter(|a| a.status == 200)
        .and_then(|a| chatgpt::session(&a.body, None));
    if stop.load(Ordering::Relaxed) {
        return Err(LEFT);
    }
    session.ok_or(Text::new(
        "登录没有完成，再试一次；一直这样，就等插件更新，或改用密钥",
        "Sign-in didn’t finish. Try again. If this keeps happening, wait for an update to this extension, or use an API key."
    ))
}

/// Waits until the code was typed. Gives what the tokens are asked for with.
fn typed(ways: &Ways, stop: &AtomicBool, device: &Device) -> Result<Vec<u8>, Text> {
    let began = Instant::now();
    let mut paused = 0;
    loop {
        for _ in 0..device.interval * 4 {
            std::thread::sleep(ways.second / 4);
            if stop.load(Ordering::Relaxed) {
                return Err(LEFT);
            }
        }
        paused += device.interval;
        if began.elapsed().as_secs().max(paused.into()) > chatgpt::CODE_LIFE {
            return Err(Text::new(
                "登录码过期了，再试一次",
                "The sign-in code expired. Try again.",
            ));
        }
        let body = chatgpt::ask_after(device);
        // One that does not come is asked for again.
        let Ok(answer) = patiently(ways, chatgpt::DEVICE_TOKEN, chatgpt::json_headers(), body)
        else {
            continue;
        };
        match chatgpt::poll(answer.status, &answer.body) {
            Poll::Pending => {}
            Poll::Granted(form) => return Ok(form),
            Poll::Refused => {
                return Err(Text::new(
                    "OpenAI 没有接受这次登录，再试一次",
                    "OpenAI didn’t accept this sign-in. Try again.",
                ))
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::sync::Mutex;

    use serde_json::json;

    use crate::canvas::net::Answer;
    use crate::canvas::work::tests::{say, ways};
    use crate::wallet::tests::Folder;

    /// OpenAI's side of it, where the code is typed after it was asked for `after` times.
    pub fn openai(after: usize) -> impl Fn(&str) -> Option<Answer> + Send + Sync {
        let asked = Mutex::new(0);
        move |url| {
            Some(match url {
                chatgpt::USER_CODE => say(
                    200,
                    json!({"device_auth_id": "d", "user_code": "ABCD-1234", "interval": "5"}),
                ),
                chatgpt::DEVICE_TOKEN => {
                    let mut asked = asked.lock().unwrap();
                    *asked += 1;
                    if *asked <= after {
                        return Some(say(403, json!({})));
                    }
                    say(
                        200,
                        json!({"authorization_code": "c", "code_verifier": "v"}),
                    )
                }
                chatgpt::TOKEN => Answer {
                    body: chatgpt::tests::tokens("acc", "access-9", "refresh-9"),
                    ..say(200, json!({}))
                },
                _ => return None,
            })
        }
    }

    fn go(
        post: impl Fn(&str) -> Result<Answer, Lost> + Send + Sync + 'static,
    ) -> (Result<Session, Text>, String) {
        let folder = Folder::new();
        let ways = ways(&folder, move |url, _, _| post(url));
        let mut code = String::new();
        let done = run(&ways, &AtomicBool::new(false), |c| code = c);
        (done, code)
    }

    #[test]
    fn one_signs_in_once_the_code_is_typed() {
        let service = openai(3);
        let (done, code) = go(move |url| service(url).ok_or(Lost::Unsent));
        let session = done.unwrap();
        assert_eq!((&*session.access, &*session.account), ("access-9", "acc"));
        assert_eq!(
            (session.plan.as_deref(), &*code),
            (Some("plus"), "ABCD-1234")
        );
    }

    #[test]
    fn why_there_is_no_sign_in_is_said() {
        assert!(go(|_| Err(Lost::Unsent)).0.unwrap_err().contains("连不上"));
        assert!(go(|_| Ok(say(404, json!({}))))
            .0
            .unwrap_err()
            .contains("设备码登录"));
        assert!(go(|_| Ok(say(500, json!({}))))
            .0
            .unwrap_err()
            .contains("没有给登录码"));
        let never = openai(usize::MAX);
        let (done, _) = go(move |url| service_or_silence(&never, url));
        assert!(done.unwrap_err().contains("过期"));
        let refused = openai(0);
        let (done, _) = go(move |url| match url {
            chatgpt::DEVICE_TOKEN => Ok(say(400, json!({}))),
            _ => refused(url).ok_or(Lost::Unsent),
        });
        assert!(done.unwrap_err().contains("没有接受"));
    }

    /// Every answer to whether the code was typed is lost, which is no reason to give up before its time.
    fn service_or_silence(
        service: &impl Fn(&str) -> Option<Answer>,
        url: &str,
    ) -> Result<Answer, Lost> {
        match url {
            chatgpt::DEVICE_TOKEN => Err(Lost::Silent),
            _ => service(url).ok_or(Lost::Unsent),
        }
    }

    #[test]
    fn who_changes_their_mind_is_left_alone() {
        let folder = Folder::new();
        let service = openai(usize::MAX);
        let ways = ways(&folder, move |url, _, _| service(url).ok_or(Lost::Unsent));
        let stop = AtomicBool::new(false);
        let done = run(&ways, &stop, |_| stop.store(true, Ordering::Relaxed));
        assert_eq!(done, Err(LEFT));
    }
}
