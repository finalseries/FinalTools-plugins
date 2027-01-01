//! The services, the accounts with them, and what is known of a plan.

use std::fmt;

use lang::{tr, trf};
use serde::{Deserialize, Serialize};

/// In the order of their rings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Service {
    Claude,
    ChatGpt,
    Grok,
    Gemini,
    Antigravity,
    OpenCode,
}

pub const ALL: [Service; 6] = [
    Service::Claude,
    Service::ChatGpt,
    Service::Grok,
    Service::Gemini,
    Service::Antigravity,
    Service::OpenCode,
];

impl Service {
    pub fn name(self) -> &'static str {
        match self {
            Service::Claude => "Claude",
            Service::ChatGpt => "ChatGPT",
            Service::Grok => "Grok",
            Service::Gemini => "Gemini",
            Service::Antigravity => "Antigravity",
            Service::OpenCode => "OpenCode",
        }
    }

    /// What is asked, as the person knows it: a program, or the service itself.
    pub fn program(self) -> &'static str {
        match self {
            Service::Claude => "Claude Code",
            Service::ChatGpt => "Codex",
            Service::Grok => "Grok CLI",
            Service::Gemini => "Gemini",
            Service::Antigravity => "Antigravity CLI",
            Service::OpenCode => "OpenCode",
        }
    }

    pub fn command(self) -> &'static str {
        match self {
            Service::Claude => "claude",
            Service::ChatGpt => "codex",
            Service::Grok => "grok",
            Service::Gemini => "gemini",
            Service::Antigravity => "agy",
            Service::OpenCode => "opencode",
        }
    }

    /// Whether the person can add accounts here: its program can be signed in once more in another folder, or there is none.
    pub fn takes_more(self) -> bool {
        matches!(self, Service::ChatGpt | Service::Antigravity) || self.asked_here()
    }

    /// Whether the plug-in asks it, and no program: each of its accounts was added.
    pub fn asked_here(self) -> bool {
        self.by_key() || self == Service::Gemini
    }

    /// Whether it is asked with a key the person typed here.
    pub fn by_key(self) -> bool {
        self == Service::OpenCode
    }

    pub fn logo(self, dark: bool) -> &'static [u8] {
        match (self, dark) {
            (Service::Claude, _) => include_bytes!("../logos/claude.png"),
            (Service::ChatGpt, true) => include_bytes!("../logos/openai-dark.png"),
            (Service::ChatGpt, false) => include_bytes!("../logos/openai-light.png"),
            (Service::Grok, true) => include_bytes!("../logos/grok-dark.png"),
            (Service::Grok, false) => include_bytes!("../logos/grok-light.png"),
            (Service::Gemini, _) => include_bytes!("../logos/gemini.png"),
            (Service::Antigravity, _) => include_bytes!("../logos/antigravity.png"),
            (Service::OpenCode, true) => include_bytes!("../logos/opencode-dark.png"),
            (Service::OpenCode, false) => include_bytes!("../logos/opencode-light.png"),
        }
    }
}

/// Somebody's account with a service. The first is the one its program is signed in with; the others are the person's too,
/// each signed in once more in a folder of the plug-in's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub struct Account {
    pub service: Service,
    pub number: u8,
}

impl Account {
    pub fn first(service: Service) -> Account {
        Account { service, number: 1 }
    }

    /// Whether the person added it here.
    pub fn added(self) -> bool {
        self.number > 1
    }

    /// Which of its service's accounts it is, as the person counts: where there is no program the first is one that was added.
    pub fn nth(self) -> u8 {
        self.number - u8::from(self.service.asked_here())
    }
}

impl fmt::Display for Account {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(self.service.command())?;
        match self.number {
            1 => Ok(()),
            number => write!(f, "-{number}"),
        }
    }
}

impl From<Account> for String {
    fn from(account: Account) -> String {
        account.to_string()
    }
}

impl TryFrom<String> for Account {
    type Error = String;

    /// Only as it is written: it is a folder's name too.
    fn try_from(text: String) -> Result<Account, String> {
        let (command, number) = match text.split_once('-') {
            None => (text.as_str(), 1),
            // Parsing a u8 alone would also accept a plus sign or leading zeros.
            Some((command, suffix)) => match suffix.parse::<u8>() {
                Ok(number @ 2..) if !suffix.starts_with(['+', '0']) => (command, number),
                _ => return Err(text),
            },
        };
        ALL.into_iter()
            .find(|service| {
                service.command() == command
                    && if number == 1 {
                        !service.asked_here()
                    } else {
                        service.takes_more()
                    }
            })
            .map(|service| Account { service, number })
            .ok_or(text)
    }
}

/// Minutes.
pub const WEEK: u32 = 7 * 24 * 60;

/// One of a plan's limits: so much in so long.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limit {
    pub minutes: u32,
    /// Percent that are left.
    pub left: u8,
    /// When it starts anew, in Unix seconds.
    pub resets: Option<u64>,
}

impl Limit {
    pub fn new(minutes: u32, left: f64, resets: Option<u64>) -> Limit {
        let left = left.clamp(0.0, 100.0).round() as u8;
        Limit {
            minutes,
            left,
            resets,
        }
    }

    fn holds(&self, now: u64) -> bool {
        self.resets.is_none_or(|resets| resets > now)
    }

    /// Percent of its time that are left at `now`, where both its length and its end are known.
    pub fn time_left(&self, now: u64) -> Option<u8> {
        let all = u64::from(self.minutes) * 60;
        let left = self.resets?.saturating_sub(now).min(all);
        (left * 100 + all / 2).checked_div(all).map(|p| p as u8)
    }

    /// As it stands beside its number. In English it goes before `limit`, too: `5-hour limit`.
    pub fn name(&self) -> String {
        match self.minutes {
            0 => tr!("目前", "Current").into(),
            WEEK => tr!("本周", "Weekly").into(),
            // A calendar month, whichever.
            40_320..=44_640 => tr!("本月", "Monthly").into(),
            m if m % WEEK == 0 => trf!("{} 周", "{}-week", m / WEEK),
            m if m % 1_440 == 0 => trf!("{} 天", "{}-day", m / 1_440),
            m if m % 60 == 0 => trf!("{} 小时", "{}-hour", m / 60),
            m => trf!("{m} 分钟", "{m}-minute"),
        }
    }
}

/// A card that fills the limits again (重置卡).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    /// What it is used by, where it can be used from here.
    pub id: Option<String>,
    pub expires: Option<u64>,
}

impl Card {
    fn holds(&self, now: u64) -> bool {
        self.expires.is_none_or(|expires| expires > now)
    }
}

/// What a service's program said.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Reading {
    /// When, in Unix seconds.
    pub at: u64,
    pub limits: Vec<Limit>,
    /// The address the account is signed in with, and when that was said.
    pub mail: Option<String>,
    pub mail_at: u64,
    pub cards: Vec<Card>,
}

impl Reading {
    /// Those that still hold at `now`, the longest first: one that started anew since says nothing any more.
    pub fn limits(&self, now: u64) -> Vec<&Limit> {
        let mut limits: Vec<_> = self.limits.iter().filter(|l| l.holds(now)).collect();
        limits.sort_by_key(|l| std::cmp::Reverse(l.minutes));
        limits
    }

    /// The one an account is told by: the week's, or the longest where there is none.
    pub fn first(&self, now: u64) -> Option<&Limit> {
        let limits = self.limits(now);
        let week = limits.iter().find(|l| l.minutes == WEEK);
        week.or(limits.first()).copied()
    }

    /// Those that can be used yet, the one that is over first at the beginning.
    pub fn cards(&self, now: u64) -> Vec<&Card> {
        let mut cards: Vec<_> = self.cards.iter().filter(|c| c.holds(now)).collect();
        cards.sort_by_key(|c| c.expires.unwrap_or(u64::MAX));
        cards
    }

    /// Whether nothing it says is over.
    pub fn holds(&self, now: u64) -> bool {
        self.limits.iter().all(|l| l.holds(now)) && self.cards.iter().all(|c| c.holds(now))
    }
}

/// Why there is nothing to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The program is not there.
    Missing,
    /// Nobody is signed in with a plan.
    SignedOut,
    /// It did not answer in time.
    Silent,
    /// It said something else, or nothing that is understood.
    Unknown,
}

impl Failure {
    pub fn words(self, service: Service) -> String {
        let program = service.program();
        match self {
            // Which of the two it is, the service does not always say.
            Failure::SignedOut if service.by_key() => {
                trf!(
                    "{program} 的密钥不能用，或没有 Go 订阅",
                    "{program} key doesn’t work, or has no Go subscription"
                )
            }
            Failure::SignedOut if service == Service::Gemini => tr!(
                "没有登录 Gemini，或登录过期了",
                "Not signed in to Gemini, or the sign-in expired"
            )
            .into(),
            // Only signing in says so: it is what shows Google's page.
            Failure::Missing if service == Service::Gemini => tr!(
                "这台电脑打不开 Google 的登录页，要先装好 Microsoft Edge WebView2",
                "Couldn’t open Google’s sign-in page. Install Microsoft Edge WebView2 first"
            )
            .into(),
            Failure::Missing => trf!("没有找到 {program}", "Couldn’t find {program}"),
            Failure::SignedOut => trf!(
                "{program} 没有用订阅账号登录",
                "{program} isn’t signed in to a plan"
            ),
            Failure::Silent => trf!("{program} 没有回应", "{program} didn’t respond"),
            Failure::Unknown => trf!(
                "没有从 {program} 查到额度",
                "Couldn’t get usage from {program}"
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_limit_is_named_by_how_long_it_goes_over() {
        let named = |m| Limit::new(m, 0.0, None).name();
        let all = [300, 1_440, 10_080, 20_160, 43_200, 44_640, 90, 0].map(named);
        let wanted = [
            "5 小时",
            "1 天",
            "本周",
            "2 周",
            "本月",
            "本月",
            "90 分钟",
            "目前",
        ];
        assert_eq!(all, wanted);
        let all = lang::with(lang::Lang::En, || {
            [300, 1_440, 10_080, 20_160, 43_200, 90, 0].map(named)
        });
        let wanted = [
            "5-hour",
            "1-day",
            "Weekly",
            "2-week",
            "Monthly",
            "90-minute",
            "Current",
        ];
        assert_eq!(all, wanted);
    }

    #[test]
    fn the_time_left_is_a_part_of_the_whole() {
        let left = |minutes, resets| Limit::new(minutes, 0.0, resets).time_left(1_000);
        assert_eq!(left(300, Some(1_000 + 300 * 60)), Some(100));
        assert_eq!(left(300, Some(1_000 + 150 * 60)), Some(50));
        assert_eq!(left(300, Some(1_000)), Some(0));
        // A month may be longer than it was said to be, and a clock may be wrong.
        assert_eq!(left(300, Some(1_000_000)), Some(100));
        assert_eq!(left(300, Some(3)), Some(0));
        assert_eq!((left(300, None), left(0, Some(2_000))), (None, None));
    }

    #[test]
    fn a_limit_that_started_anew_says_nothing() {
        let limits = vec![
            Limit::new(300, 100.4, Some(50)),
            Limit::new(10_080, -3.0, Some(200)),
            Limit::new(60, 49.5, None),
        ];
        let reading = Reading {
            limits,
            ..Reading::default()
        };
        let at = |now| {
            reading
                .limits(now)
                .iter()
                .map(|l| l.left)
                .collect::<Vec<_>>()
        };
        assert_eq!(at(49), [0, 100, 50]);
        assert_eq!(at(50), [0, 50]);
        assert_eq!(at(200), [50]);
    }

    #[test]
    fn an_account_is_told_by_its_week() {
        let first = |minutes: &[u32]| {
            let limits = minutes.iter().map(|m| Limit::new(*m, 50.0, None));
            let limits = limits.collect();
            let reading = Reading {
                limits,
                ..Reading::default()
            };
            reading.first(0).map(|l| l.minutes)
        };
        assert_eq!(first(&[300, WEEK, 43_200]), Some(WEEK));
        assert_eq!(first(&[300, 43_200]), Some(43_200));
        assert_eq!((first(&[300]), first(&[])), (Some(300), None));
    }

    #[test]
    fn a_card_that_is_over_is_none() {
        let card = |expires| Card { id: None, expires };
        let reading = Reading {
            cards: vec![card(None), card(Some(20)), card(Some(10))],
            ..Reading::default()
        };
        let at = |now| {
            let cards = reading.cards(now);
            cards.iter().map(|c| c.expires).collect::<Vec<_>>()
        };
        assert_eq!(at(9), [Some(10), Some(20), None]);
        assert_eq!(at(10), [Some(20), None]);
        assert_eq!([9, 10].map(|now| reading.holds(now)), [true, false]);
    }

    #[test]
    fn an_account_is_written_in_one_way() {
        let read = |text: &str| Account::try_from(text.to_string()).ok();
        assert_eq!(read("claude"), Some(Account::first(Service::Claude)));
        let second = read("agy-2").unwrap();
        assert_eq!((second.service, second.number), (Service::Antigravity, 2));
        assert_eq!(
            (second.to_string().as_str(), second.added()),
            ("agy-2", true)
        );
        for bad in [
            "",
            "AGY",
            " agy",
            "agy ",
            "agy-",
            "agy-1",
            "agy-02",
            "agy-0",
            "agy-256",
            "agy-+2",
            "agy--2",
            "agy-２",
            "agy- 2",
            "agy-2 ",
            "agy-2-3",
            "agy-2x",
            "claude-2",
            "grok-2",
            "..",
            "opencode",
            "gemini",
            "agy-2/..",
            r"accounts\codex-2",
        ] {
            assert_eq!(Account::try_from(bad.to_string()), Err(bad.to_string()));
        }
    }

    #[test]
    fn every_account_name_round_trips() {
        for service in ALL {
            let most = if service.takes_more() { u8::MAX } else { 1 };
            for number in 1 + u8::from(service.asked_here())..=most {
                let account = Account { service, number };
                assert_eq!(Account::try_from(account.to_string()), Ok(account));
            }
        }
    }

    #[test]
    fn a_logo_is_a_picture_the_row_takes() {
        for (service, dark) in ALL.iter().flat_map(|s| [(s, true), (s, false)]) {
            let logo = service.logo(dark);
            assert!(logo.starts_with(b"\x89PNG") && logo.len() < 20 << 10);
        }
    }
}
