//! The servers a test may be made with. They answer the same two addresses: `GET /__down?bytes=N` with N bytes, and
//! `POST /__up?bytes=N`, which takes N bytes and forgets them.

use lang::Text;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    /// As the panel calls it.
    pub name: String,
    pub host: String,
    pub port: u16,
    /// Over HTTPS. Only the server of the tests is not.
    pub secure: bool,
}

/// In the order they are asked: the next one only when the one before does not answer.
pub fn servers() -> Vec<Server> {
    vec![Server {
        name: "Cloudflare".into(),
        host: "speed.cloudflare.com".into(),
        port: 443,
        secure: true,
    }]
}

pub fn down(bytes: u32) -> String {
    format!("/__down?bytes={bytes}")
}

pub fn up(bytes: u32) -> String {
    format!("/__up?bytes={bytes}")
}

/// How long the server itself worked on its answer, in milliseconds, from the values of its `Server-Timing` headers: the
/// whole when it says so, otherwise its parts together. As Cloudflare's own test counts it.
pub fn worked(timings: &[String]) -> f64 {
    let mut parts = 0.0;
    for entry in timings.iter().flat_map(|value| value.split(',')) {
        let mut fields = entry.split(';').map(str::trim);
        let name = fields.next().unwrap_or_default();
        let took = fields.find_map(|field| field.strip_prefix("dur="));
        let took = took.and_then(|ms| ms.parse::<f64>().ok());
        let Some(took) = took.filter(|ms| ms.is_finite() && *ms >= 0.0) else {
            continue;
        };
        match name {
            "cfReqDur" => return took,
            _ if name.starts_with("cfSpeed") => parts += took,
            _ => {}
        }
    }
    parts
}

/// The data centre that answered, by the code of its airport: the end of a `CF-RAY`, `a6ee7650eed34a01-TPE`.
pub fn place(ray: &str) -> Option<String> {
    let (_, code) = ray.trim().rsplit_once('-')?;
    let is_code = code.len() == 3 && code.bytes().all(|b| b.is_ascii_uppercase());
    is_code.then(|| code.into())
}

/// The codes of a city's data centres, and its name.
type City = (&'static [&'static str], Text);

/// The cities that a person reading Chinese is likely to be sent to.
#[rustfmt::skip]
const CITIES: &[City] = &[
    (&["TPE"], Text::new("台北", "Taipei")),
    (&["KHH"], Text::new("高雄", "Kaohsiung")),
    (&["HKG"], Text::new("香港", "Hong Kong")),
    (&["MFM"], Text::new("澳门", "Macao")),
    (&["PEK", "PKX"], Text::new("北京", "Beijing")),
    (&["SHA", "PVG"], Text::new("上海", "Shanghai")),
    (&["CAN"], Text::new("广州", "Guangzhou")),
    (&["SZX"], Text::new("深圳", "Shenzhen")),
    (&["CTU", "TFU"], Text::new("成都", "Chengdu")),
    (&["NRT", "HND"], Text::new("东京", "Tokyo")),
    (&["KIX"], Text::new("大阪", "Osaka")),
    (&["FUK"], Text::new("福冈", "Fukuoka")),
    (&["OKA"], Text::new("冲绳", "Okinawa")),
    (&["ICN"], Text::new("首尔", "Seoul")),
    (&["SIN"], Text::new("新加坡", "Singapore")),
    (&["KUL"], Text::new("吉隆坡", "Kuala Lumpur")),
    (&["JHB"], Text::new("新山", "Johor Bahru")),
    (&["BKK"], Text::new("曼谷", "Bangkok")),
    (&["HAN"], Text::new("河内", "Hanoi")),
    (&["SGN"], Text::new("胡志明市", "Ho Chi Minh City")),
    (&["MNL"], Text::new("马尼拉", "Manila")),
    (&["CGK"], Text::new("雅加达", "Jakarta")),
    (&["BOM"], Text::new("孟买", "Mumbai")),
    (&["DEL"], Text::new("新德里", "New Delhi")),
    (&["DXB"], Text::new("迪拜", "Dubai")),
    (&["SYD"], Text::new("悉尼", "Sydney")),
    (&["MEL"], Text::new("墨尔本", "Melbourne")),
    (&["AKL"], Text::new("奥克兰", "Auckland")),
    (&["LAX"], Text::new("洛杉矶", "Los Angeles")),
    (&["SJC"], Text::new("圣何塞", "San Jose")),
    (&["SFO"], Text::new("旧金山", "San Francisco")),
    (&["SEA"], Text::new("西雅图", "Seattle")),
    (&["DEN"], Text::new("丹佛", "Denver")),
    (&["DFW"], Text::new("达拉斯", "Dallas")),
    (&["ORD"], Text::new("芝加哥", "Chicago")),
    (&["ATL"], Text::new("亚特兰大", "Atlanta")),
    (&["MIA"], Text::new("迈阿密", "Miami")),
    (&["IAD"], Text::new("华盛顿", "Washington, D.C.")),
    (&["EWR", "JFK"], Text::new("纽约", "New York")),
    (&["BOS"], Text::new("波士顿", "Boston")),
    (&["YVR"], Text::new("温哥华", "Vancouver")),
    (&["YYZ"], Text::new("多伦多", "Toronto")),
    (&["LHR"], Text::new("伦敦", "London")),
    (&["MAN"], Text::new("曼彻斯特", "Manchester")),
    (&["CDG"], Text::new("巴黎", "Paris")),
    (&["AMS"], Text::new("阿姆斯特丹", "Amsterdam")),
    (&["FRA"], Text::new("法兰克福", "Frankfurt")),
    (&["MUC"], Text::new("慕尼黑", "Munich")),
    (&["ZRH"], Text::new("苏黎世", "Zurich")),
    (&["VIE"], Text::new("维也纳", "Vienna")),
    (&["MXP"], Text::new("米兰", "Milan")),
    (&["MAD"], Text::new("马德里", "Madrid")),
    (&["ARN"], Text::new("斯德哥尔摩", "Stockholm")),
    (&["DME"], Text::new("莫斯科", "Moscow")),
];

/// The city of a data centre.
pub fn city(code: &str) -> Option<Text> {
    let found = CITIES.iter().find(|(codes, _)| codes.contains(&code));
    found.map(|(_, name)| *name)
}

/// The city that was kept with a result by its Chinese name, as results were until 0.2.0.
pub fn kept_as(name: &str) -> Option<Text> {
    let all = CITIES.iter().map(|(_, name)| *name);
    all.into_iter().find(|city| city.both()[0] == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_servers_own_time_is_read() {
        let worked = |values: &[&str]| {
            let values: Vec<String> = values.iter().map(|v| v.to_string()).collect();
            super::worked(&values)
        };
        assert_eq!(worked(&["cfSpeedEdge;dur=3, cfSpeedWorker;dur=14"]), 17.0);
        assert_eq!(worked(&["cfSpeedEdge;dur=10, cfReqDur;dur=45.5"]), 45.5);
        let other = "cfL4;desc=\"?proto=TCP&rtt=4080\"";
        assert_eq!(worked(&[other, "cfSpeedEdge; dur=2"]), 2.0);
        for nothing in ["", other, "cfReqDur", "cfReqDur;dur=x", "cfReqDur;dur=-1"] {
            assert_eq!(worked(&[nothing]), 0.0, "{nothing}");
        }
    }

    #[test]
    fn the_data_centre_is_read() {
        assert_eq!(place("a6ee7650eed34a01-TPE").as_deref(), Some("TPE"));
        for none in ["", "a6ee7650eed34a01", "a-tpe", "a-TPEX"] {
            assert_eq!(place(none), None);
        }
        assert_eq!(city("KHH").map(Text::both), Some(["高雄", "Kaohsiung"]));
        assert_eq!(kept_as("高雄"), city("KHH"));
        assert_eq!((city("TST"), kept_as("TST")), (None, None));
    }
}
