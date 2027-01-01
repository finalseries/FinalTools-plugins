//! What days and times look like in Chinese and English, as patterns. Each is looked for at one place of a text, and may look at what
//! is before and after it there.

use std::sync::LazyLock;

use fancy_regex::{Captures, Regex, RegexInput};

pub type Rule = LazyLock<Regex>;

/// Where a rule matched, and where that ends.
pub struct Match<'t> {
    all: Captures<'t, str>,
    pub to: usize,
}

impl<'t> Match<'t> {
    pub fn get(&self, group: usize) -> Option<&'t str> {
        self.all.get(group).map(|m| m.as_str())
    }

    /// One that is always there.
    pub fn text(&self, group: usize) -> &'t str {
        self.get(group).unwrap_or("")
    }
}

/// `rule` at `i`. One that takes too many steps is as none.
pub fn at<'t>(rule: &Rule, text: &'t str, i: usize) -> Option<Match<'t>> {
    let here = RegexInput::new(text).from_pos(i).anchored(true);
    let all = rule.captures_input(here).ok()??;
    let to = all.get(0)?.end();
    Some(Match { all, to })
}

/// Past what a rule that may be of nothing takes at `i`.
pub fn past(rule: &Rule, text: &str, i: usize) -> usize {
    at(rule, text, i).map_or(i, |m| m.to)
}

pub fn found(rule: &Rule, text: &str) -> bool {
    rule.is_match(text).unwrap_or(false)
}

pub fn first<'t>(rule: &Rule, text: &'t str) -> Option<&'t str> {
    Some(rule.find(text).ok()??.as_str())
}

/// Whether a rule for one character takes `c`.
pub fn is(rule: &Rule, c: char) -> bool {
    found(rule, c.encode_utf8(&mut [0; 4]))
}

/// `\d` is one of ten digits here, and not one of any writing.
fn made(pattern: &str) -> Regex {
    let pattern = pattern.replace(r"\d", "[0-9]");
    Regex::new(&pattern).expect("a pattern that is right")
}

macro_rules! rules {
    ($($(#[$note:meta])* $name:ident = $($part:expr),+;)+) => {
        $($(#[$note])* pub static $name: Rule = LazyLock::new(|| made(&[$($part),+].concat()));)+
        #[cfg(test)]
        pub static ALL: &[&Rule] = &[$(&$name),+];
    };
}

const PERIODS: &str = "凌晨|一大早|大清早|大早上|清早|清晨|早上|上午|正午|中午|午后|下午|傍晚|今夜|夜晚|晚上|夜间|夜里|深夜|半夜|午夜";
/// 周 and what is said for it.
const ZH_W: &str = "(?:周|星期|礼拜)";
const ZH_WD: &str = "[一二三四五六日天]";
const EN_WEEK: &str =
    "sunday|monday|mon|tuesday|tues|tue|wednesday|wed|thursday|thurs|thur|thu|friday|fri|saturday";
const EN_WEEK_NAMES: &str = "sunday|monday|mon|tuesday|tues|tue|wednesday|wed|thursday|thurs|thur|thu|friday|fri|saturday|sat|sun";
const EN_MONTH: &str = "jan(?:uary)?|feb(?:ruary)?|mar(?:ch)?|apr(?:il)?|may|june?|july?|aug(?:ust)?|sept?(?:ember)?|oct(?:ober)?|nov(?:ember)?|dec(?:ember)?";
const NTH: &str = r"\d{1,2}(?:st|nd|rd|th)?";

/// A number of up to two digits: 三, 两, 十五, 二十, 零五; and those written as two digits are.
const ZH_NUM: &str = "[二三四五]?十[一二三四五六七八九]?|零?[一二三四五六七八九]|两|零";
const ZH_TWO: &str = "[二三四五]?十[一二三四五六七八九]?|零[一二三四五六七八九]";
const ZH_DAY_NUM: &str = "[二三]?十[一二三四五六七八九]?|[一二三四五六七八九]";
const ZH_MONTH: &str = r"\d{1,2}|十[一二]?|[一二三四五六七八九]";
pub const ZH_DIGITS: &str = "零〇一二两三四五六七八九十百千万";

/// Between the two ends of a span, or the first and the last of several days.
const TO: &str = "[-–—~～到至]";
/// What goes on from 日 to another word: 日程, 日语.
const NOT_DAY: &str = "程常报记本语用子";
/// Not 3 号楼, 2 号线, 五号电池 and the like.
const NUMBERED: &str = "号(?![楼线店门院馆厅房室位床台车机码字球窗口电])";
/// After a date in digits: 12/25号, 2026-12-25日, but not the 日 of 12/25日语课.
const SIGN: &str =
    "(?:号(?![楼线店门院馆厅房室位床台车机码字球窗口电])|日(?![程常报记本语用子元]))";
const ZH_OF_WEEK: &str =
    r"(?:周|星期|礼拜)(?:(?:\s*(?:的\s*)?(?:周|星期|礼拜))?[一二三四五六日天])?";
const LUNAR_MONTH: &str = r"闰?(?:[正冬腊]|十[一二]?|[一二三四五六七八九])月\s*";
/// 12月25日; before a time, or the part of the day it is in, the month and the number alone: 12月31晚上8点. Two groups.
macro_rules! zh_month_day {
    () => {
        r"(\d{1,2}|十[一二]?|[一二三四五六七八九])\s*月\s*(\d{1,2}|[二三]?十[一二三四五六七八九]?|[一二三四五六七八九])(?:\s*[日号]|(?<=\d)(?=\s*(?:凌晨|一大早|大清早|大早上|清早|清晨|早上|上午|正午|中午|午后|下午|傍晚|今夜|夜晚|晚上|夜间|夜里|深夜|半夜|午夜|[早晚]\s*(?:\d|(?:[二三四五]?十[一二三四五六七八九]?|零?[一二三四五六七八九]|两|零)\s*点))|\s+\d{1,2}\s*[:：点]))"
    };
}
/// 12.25, which may be a time or a part of something too. Two groups.
macro_rules! short_date {
    () => {
        r"(\d{1,2})[./](\d{1,2})(?![./]?\d)(?:号(?![楼线店门院馆厅房室位床台车机码字球窗口电])|日(?![程常报记本语用子元]))?"
    };
}
/// Not how many times a week or how long, 每周三次, 每周三到五次 and 每周一小时, nor what is named after 日 or 一: 每周日报, 每周一题.
const NO_WEEKDAY: &str = r"(?!(?:\s*(?:[、,，/\-–—~～到至或]\s*)?(?:\d{1,3}|[一二两三四五六七八九十]{1,3}))?\s*(?:[次天遍回趟节篇顿]|个(?!体)|小时|钟头|分钟|公里|千米|页(?!面)|章(?![程节])))(?!(?<=日)[程常报记本语用子])(?!(?<=一)[题歌书练问句讲])";
const UNIT: &str = "[块万亿米斤克吨升度倍折分节]";

rules! {
    /// Punctuation and signs.
    STOP = r"^[\p{P}\p{S}]";
    NUMBER = r"^\p{N}";
    HAN = r"^\p{Han}";
    /// Not 如今天气.
    ZH_DAY = "(?<![如现当古迄])(?:大后天|今早上|今晚上|明早上|明晚上|今天|明天|后天|今早|今晚|明早|明晚)";
    /// 下周五, and 下周周五 and 下周的周五.
    ZH_WEEK = r"(?:(下|这|本)个?(?:", ZH_W, r"\s*(?:的\s*)?(?=", ZH_W, "))?)?", ZH_W, "(", ZH_WD, ")";
    /// 周末, 下周末; not one before.
    ZH_WEEKEND = "(下个?|这个?|本)?", ZH_W, "末";
    /// The other days written after one of the week: the 三五 of 周一三五, the 周日 of 周六周日, the 日 of 周六日 but not of 周六日程.
    MORE_WEEK = r"(?:[、/]?[一二三四五六日]){2,}|[、/][一二三四五六日](?![点分刻天\d])|(?:", ZH_W, ZH_WD, ")+|(?<=六)日(?![", NOT_DAY, "])";
    FULL_DATE = r"(\d{4}|[今明去前])\s*年\s*", zh_month_day!(), r"|(20\d\d)([-/.])(\d{1,2})\5(\d{1,2})(?!\d)", SIGN, "?";
    /// 12/25, and with a dot only 12.25号, for 12.25 may be a time or an amount.
    MONTH_DAY = zh_month_day!(), r"|(\d{1,2})(?:/|\.(?=\d{1,2}", SIGN, r"))(\d{1,2})(?:", SIGN, r"|(?![\d/]))";
    OF_MONTH = r"(本|这个?|下个?)月\s*(\d{1,2}|", ZH_DAY_NUM, r")\s*[日号]";
    DAY_OF = r"(\d{1,2}|", ZH_DAY_NUM, r")\s*(?:", NUMBERED, "|(日))";
    /// The day of the week beside a date, which says no more: 12月25日（周五）, Jan 19 (Tue), Jan 19, Tue.
    WEEK_NOTE = r"(?i)\s*(?:[（(]\s*(?:", ZH_W, "?(", ZH_WD, ")|(", EN_WEEK_NAMES, r"))\.?\s*[)）]|(?:[,，]\s*)?", ZH_W, "(", ZH_WD, r")|,\s*(", EN_WEEK, ")(?![a-z]))";
    /// Between a day of the week and the date it is, and after it: 周五（12月25日）, Fri, Jan 19.
    DATE_NOTE = r"\s*[（(,，]?\s*";
    OPEN = r"\s*[（(]\s*";
    NOTE_END = r"\s*[)）]";
    /// The same in short, 周五 12.25, 明天（12/9）; and on to another, 周五 12.25-12.27.
    SHORT_NOTE = r"\s*(?:[（(]\s*", short_date!(), r"\s*[)）]|(?:[,，]\s*)?", short_date!(), r"(\s*", TO, r"\s*", short_date!(), ")?)";
    /// Days that are gone, come again, go by another, by the lunar calendar or are no one day: 昨天, 上周五, 每周, 次日, 第二天, 农历八月十五,
    /// 下个月, 月初, 改天.
    ZH_OTHER = r"[当那次隔][天晚日]|[前后头]一[天晚日]|头[天晚]|改天|过[几两]天|(?:[几数]|[一二两三四五六七八九]{2})\s*(?:天|个?(?:周|星期|礼拜|月))[以之]?后|第\s*(?:\d{1,2}|", ZH_NUM, r")\s*(?:[天晚日]|个?", ZH_OF_WEEK, r"后?)|每\s*(?:\d{1,3}|", ZH_NUM, r")\s*个?", ZH_W, ZH_WD, "?|大?前[天晚]|昨[天晚日]|(?:每个?|上上?个?|下下个?)", ZH_W, "末|(?:每个?|上上?个?|下下?个?|这个?|本)(?:", ZH_OF_WEEK, r"|月(?:[底末初]|\s*(?:\d{1,2}|", ZH_DAY_NUM, r")\s*[日号])?)|月?[上中下]旬|[月年]初|月中(?!午)|(?:农历|阴历|旧历)\s*(?:(?:\d{1,2}月\s*|", LUNAR_MONTH, r")?(?:\d{1,2}|", LUNAR_DAY, r")\s*[日号]?)?";
    /// Days with a name, and those that may be lunar ones; a time right after is theirs, 元旦早上9点 and 八月十五晚上8点, but by themselves they
    /// are more often in some thing's name, as in 元旦晚会.
    ZH_NAMED = "(?:元宵|清明|端午|七夕|中秋|重阳|国庆|圣诞|腊八)节?|元旦|春节|除夕|平安夜|跨年|小年|冬至|夏至|(?:情人|妇女|植树|劳动|青年|母亲|儿童|父亲|教师|万圣|感恩|光棍)节|双(?:十[一二]|1[12])|(?<![", ZH_DIGITS, r"第\d])(?:[五六]一|十一|618)|年?三十|大?年初[一二三四五六七八九十]|", LUNAR_MONTH, LUNAR_DAY, r"(?!\s*[日号])";
    /// Several days of a month, their numbers first: 25-27号, 12月25-27日; and what may be a day or not, before a time: 12-25 15:00,
    /// 12.25下午3点, 12.25 14.20.
    ZH_DAYS_OF = r"(?:\d{4}\s*年\s*)?(?:\d{1,2}\s*月\s*)?\d{1,2}\s*", TO, r"\s*\d{1,2}\s*(?:", NUMBERED, r"|日)|\d{1,2}[-.]\d{1,2}(?=\s*(?:", PERIODS, r"|[早晚]\s*\d)|\s+\d{1,2}\s*[:：点.])";
    /// The end of a month, 12月底 or 下个月底; of a year, 年底 or 明年年底; and the start of the next, 下月初 and 明年初. Not 底薪.
    ZH_MONTH_END = "(?:(", ZH_MONTH, r")\s*|(本|这个?|下个?))?月(?:底(?!薪)|末|(初))";
    ZH_YEAR_END = "(今|明)?年年?(?:底(?!薪)|末|(初))";
    /// What makes a bare 月底 or 年底 some other one's, besides a date or a number before it: 3个月底, 每月底, 去年底; a full-width number too,
    /// as in １２月底, a date not read.
    OF_ANOTHER = r"^[\p{N}个上每去前]";
    EN_END = r"(?i)end\s+of\s+(?:(?:the|this)\s+)?(next\s+)?(month|year)";
    EN_DAY = r"(?i)(today|tonight|tomorrow)|(?:(next|this)\s+)?(", EN_WEEK, ")";
    /// Jan 19, January 19th, 19 Jan and 19th of January, with a year or without.
    EN_MONTH_DAY = "(?i)(?:(", EN_MONTH, r")\.?\s+(", NTH, ")|(", NTH, r")\s+(?:of\s+)?(", EN_MONTH, r")\.?)(?:,?\s+(20\d\d))?";
    /// As `ZH_OTHER`, and `ZH_DAYS_OF`: last Friday, next week, 19-21 Jan, Black Friday.
    EN_OTHER = r"(?i)yesterday|(?:good|black)\s+friday|cyber\s+monday|easter\s+(?:sunday|monday)|(?:last|every|each)\s+(?:", EN_WEEK_NAMES, r"|week(?:end)?|month|year|night)|(?:next|this)\s+(?:week(?:end)?|month|year)|week(?:end|day)s?|", NTH, r"\s*(?:[-–—]|to)\s*", NTH, r"\s+(?:of\s+)?(?:", EN_MONTH, r")\.?(?:,?\s+20\d\d)?";
    EN_NAMED = r"(?i)christmas(?:\s+(?:day|eve))?|xmas|new\s+year['’]?s?(?:\s+(?:day|eve))?|thanksgiving|halloween|easter|boxing\s+day|(?:valentine|mother|father)['’]?s\s+day|labou?r\s+day";
    EN_ON_IT = r"(?i)(?:^|[^\p{L}\p{N}_])on\s+$";
    /// What joins several days: 周五、周六, 今天和明天; and the last of them where it is none by itself: the 27日 of 12月25日到27日, the 21 of
    /// Jan 19 to 21, the Sun of Fri-Sun.
    AND = r"(?i)\s*[、/和及或&]\s*|\s+(?:and|or)\s+";
    /// And days of the week in English one after another: the wed of mon, wed and fri.
    EN_WEEK_END = "(?i)(?:^|[^a-z])(?:", EN_WEEK_NAMES, ")$";
    EN_NEXT = r"(?i)(?:\s*,)?\s*(?=(?:", EN_WEEK_NAMES, ")(?![a-z]))";
    ENDS_LIST = r"(?i)\d{1,2}(?!\d)\s*(?:$|[\d,.;]|at(?![a-z]))";
    LAST_DAY = r"(?i)(\d{1,2})(?!\d)(?:st|nd|rd|th)?(\s*(?:", NUMBERED, r"|日))?(?:,?\s+20\d\d)?|(?:sat|sun)(?![a-z])";
    JOIN = r"(?i)\s*(?:[,，]\s*)?(?:at\s+)?";
    /// Between a time and the day it is on, in English: 3pm tomorrow, 3pm on Friday.
    ON = r"(?i)\s+(?:on\s+)?";
    /// What leads to a day in English, and goes with it: by Friday, at 3pm, due on Jan 19; and what follows one in Chinese: 周五前, 25号之前,
    /// but not the 前 of 周五前端评审.
    LEAD = r"(?i)(?<!\S)(?:due\s+(?:(?:on|by|at|before|until)\s+)?|(?:on|by|at|before|until)\s+)$";
    ZH_BEFORE = r"\s*(?:之前|以前|前(?![端台往面后途期言任辈沿缀列排夕奏线置者所方天年进去来半一二三四五六七八九十两几\d]|提(?![交醒供出前])))";
    /// And the 的 before what is then, as in 明天的例会; not that of 明天的确.
    ZH_OF = "的(?![确士话])";
    /// What joins the times a span starts and ends at: 14:00-15:00, 3点到4点, 3pm to 4pm; and the days of several.
    UNTIL = r"(?i)\s*(?:[-–—~～]|到|至)\s*|\s+(?:to|through|thru|until|till)\s+";
    /// Not 最早8点, 最晚8点前, 早晚8点, 春晚8点, nor 晚一点.
    PERIOD = "(", PERIODS, r"|(?<![最更越提尽趁及太很不还早大春])[早晚](?=\s*(?:\d|(?!一\s*点)(?:", ZH_NUM, r")\s*点)))\s*";
    EN_TIME = r"(?i)(\d{1,2})(?:[:.](\d{2}))?\s*([ap])\.?m\.?";
    ZH_TIME = r"(\d{1,2}|", ZH_NUM, r")(?:[:：](\d{2})|(?<=\d)\.(\d{2})|\s*点(?:(钟)|\s*(半|一刻|三刻)|\s*(\d{1,2}|", ZH_NUM, r")\s*分|(\d{2}|", ZH_TWO, "))?)";
    /// The time a span starts at in short, what says it is one only after the time it ends at: 下午3-5点, 3-5pm.
    ZH_SHORT = r"(\d{1,2}|", ZH_NUM, r")(?=\s*", TO, r"\s*(?:\d{1,2}|", ZH_NUM, r")\s*点)";
    EN_SHORT = r"(?i)(\d{1,2})(?:[:.](\d{2}))?(?=(?:\s*[-–—~～]\s*|\s+to\s+)(\d{1,2})(?:[:.](\d{2}))?\s*([ap])\.?m(?![a-z]))";
    /// Points made, not times: 第3点, 第3-5点, 第3、4点.
    POINTS = r"第\s*(?:\d{1,2}\s*(?:[-–—~～到至、,，和及]\s*)?)*$";
    /// What after 14.20 makes it no time, but an amount, a mark, a version or a date: 14.20元, 21.10 公里, 15.50 kg, 13.50-15.50 元, 17.50/20,
    /// 14.20.1, 12.25号. A unit of one character that starts other words, as 升 does 升旗, only by itself after a blank.
    AMOUNT = r"(?i)[./]\d|[a-z]|", SIGN, r"|(?:\s*", TO, r"\s*\d+(?:\.\d+)?)?(?:", UNIT, r"|\s*(?:元(?![旦宵])|美[元金]|公[里斤]|千[米克]|[厘毫]米|小时|分钟|版|[%％‰℃°]|(?:[kcm]?m|k?g|[kmgt]b|m?l|h|hrs?|hours?|mins?|minutes?)(?![a-z])|", UNIT, r"(?=$|[\s\p{P}的元块])))";
    /// And what before it: ¥14.20, 9.30-14.20, 3.14.20, 版本 14.20, Ubuntu 22.04.
    NO_TIME = r"(?:[\p{Latin}\p{N}\p{Sc}./+×*=]|\d\s*", TO, "|版本?)$";
    /// A part of a while: 3个月, 两周, 3天, 5分钟, 两个小时, 一个半小时, 半个钟头; after it the blanks before the next part.
    ZH_PART = r"(?:(\d{1,3}|", ZH_NUM, r")\s*(?:(个\s*月)|(?:个\s*)?(周|星期|礼拜)|(天)|(分钟)|(?:个(?:\s*(半))?\s*)?(?:小时|钟头))|(半\s*个\s*月)|半(?:\s*个)?\s*(?:小时|钟头))\s*";
    /// What ends a while from now: 后, 以后, 之后; not the 后 of 后端, 后台, 后勤, 后援, 后遗症, 后续, 后期, 后备 or, after a blank, 后天, but that of
    /// 一周后续费, 两周后期末考试 and 3天后备课.
    ZH_LATER = r"[以之]后|后(?![端台勤援遗]|续(?![费约签租保订])|期(?![末中])|备(?![考课案份货])|(?<=\s后)天)";
    /// Before it, that it is only up to there: 一到两周后, 3-5天后.
    UP_TO = r"(?:\d|[一二两三四五六七八九十])\s*(?:个?\s*(?:月|周|星期|礼拜|天|小时|钟头)|分钟)?\s*", TO, r"\s*$";
    /// Between a while from now and a day in it, which is another: 两周后的周五, 三个月后的1号, in 2 weeks on Friday.
    IN_IT = r"(?i)\s+on\s+|\s*(?:的\s*)?";
    NTH_IN_IT = r"(?i)\s+on\s+the\s+(?:\d{1,2}(?:st|nd|rd|th)|first|second|third|fourth|last)(?:\s+(?:", EN_WEEK_NAMES, "|day))?(?![a-z])";
    EN_IN = r"(?i)in\s+";
    EN_PART = r"(?i)(?:(\d{1,3})\s*(?:(months?)|(weeks?)|(days?)|(minutes?|mins?)|hours?|hrs?)|an?\s+(?:(month)|(week)|(day)|hour)|(half)\s+an\s+hour)";
    EN_AND = r"(?i)\s*(?:,\s*)?(?:and\s+)?";
    /// What makes it part of a while not read, as in an hour and a half or in 1.5 hours, or one from another time than now, as in 2 hours
    /// before departure; not a time of the day, as in 3 days 3pm.
    EN_ON = r"(?i)\s*(?:,\s*)?(?:and\s+)?(?:a\s+half|\d+(?:\.\d+)?\s*(?:minutes?|mins?|hours?|hrs?|days?)|before|after)(?![a-z])";
    /// Between the day something starts on and what follows: 从明天开始, 1月1日起，.
    ZH_SINCE = r"\s*(开始|起)?\s*[,，]?\s*";
    /// What it starts from when that is no day read: the 从明年开始 of 每天从明年开始.
    FROM_OTHER = r"([从自]\s*)[^\s\d点:：，,]{1,8}?(?:开始|起(?![床身来飞草名]))";
    SINCE_LEAD = r"(?i)(?:[从自]|(?<!\S)(?:starting|beginning|from)\s+(?:on\s+)?)$";
    /// Ours: that what follows comes again and again, before a day of the week or a time.
    EN_SHORT_DAY = "(?i)(sat|sun)(?![a-z])";
    /// What a number after 8点 is of, if not of its minutes.
    NO_MINUTES = r"一(?:起|直|定|般|共|同|边|些|块|并|旦|切|家)|(?:\d{1,3}|[", ZH_DIGITS, "]+)(?:个|位|人|名|家|场|次|份|件)";
    EVERY = r"(?i)每\s*(?:(?:(?:\d{1,3}|", ZH_NUM, r")\s*)?天都?|日(?![", NOT_DAY, r"])|(?=[早晚])|(?:(?:\d{1,3}|", ZH_NUM, r")\s*)?个?(?:", ZH_W, r"\s*(?:的\s*)?)?(?=", ZH_W, "(?:末|", ZH_WD, NO_WEEKDAY, r")))\s*|(?<![a-z0-9])every\s+(?:day(?![a-z])\s*|(?=(?:", EN_WEEK_NAMES, ")(?![a-z])))";
}

const LUNAR_DAY: &str =
    "(?:初[一二三四五六七八九十]|廿[一二三四五六七八九]?|[二三]?十[一二三四五六七八九]?|[一二三四五六七八九])";
