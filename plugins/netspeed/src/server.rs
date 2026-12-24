//! The servers a test may be made with. They answer the same two addresses: `GET /__down?bytes=N` with N bytes, and
//! `POST /__up?bytes=N`, which takes N bytes and forgets them.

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

/// The city of a data centre, for those a person reading Chinese is likely to be sent to.
pub fn city(code: &str) -> Option<&'static str> {
    Some(match code {
        "TPE" => "台北",
        "KHH" => "高雄",
        "HKG" => "香港",
        "MFM" => "澳门",
        "PEK" | "PKX" => "北京",
        "SHA" | "PVG" => "上海",
        "CAN" => "广州",
        "SZX" => "深圳",
        "CTU" | "TFU" => "成都",
        "NRT" | "HND" => "东京",
        "KIX" => "大阪",
        "FUK" => "福冈",
        "OKA" => "冲绳",
        "ICN" => "首尔",
        "SIN" => "新加坡",
        "KUL" => "吉隆坡",
        "JHB" => "新山",
        "BKK" => "曼谷",
        "HAN" => "河内",
        "SGN" => "胡志明市",
        "MNL" => "马尼拉",
        "CGK" => "雅加达",
        "BOM" => "孟买",
        "DEL" => "新德里",
        "DXB" => "迪拜",
        "SYD" => "悉尼",
        "MEL" => "墨尔本",
        "AKL" => "奥克兰",
        "LAX" => "洛杉矶",
        "SJC" => "圣何塞",
        "SFO" => "旧金山",
        "SEA" => "西雅图",
        "DEN" => "丹佛",
        "DFW" => "达拉斯",
        "ORD" => "芝加哥",
        "ATL" => "亚特兰大",
        "MIA" => "迈阿密",
        "IAD" => "华盛顿",
        "EWR" | "JFK" => "纽约",
        "BOS" => "波士顿",
        "YVR" => "温哥华",
        "YYZ" => "多伦多",
        "LHR" => "伦敦",
        "MAN" => "曼彻斯特",
        "CDG" => "巴黎",
        "AMS" => "阿姆斯特丹",
        "FRA" => "法兰克福",
        "MUC" => "慕尼黑",
        "ZRH" => "苏黎世",
        "VIE" => "维也纳",
        "MXP" => "米兰",
        "MAD" => "马德里",
        "ARN" => "斯德哥尔摩",
        "DME" => "莫斯科",
        _ => return None,
    })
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
        assert_eq!((city("KHH"), city("TST")), (Some("高雄"), None));
    }
}
