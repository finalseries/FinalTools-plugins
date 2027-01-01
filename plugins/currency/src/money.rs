//! The currencies and the coins: their codes, what they are called and how many decimals their amounts are written with.

#[derive(Debug, PartialEq, Eq)]
pub struct Currency {
    /// As ISO 4217 has it.
    pub code: &'static str,
    pub name: &'static str,
    /// As prices are written, which for some is fewer than ISO 4217 allows.
    pub decimals: usize,
    /// What else it is called, apart by spaces, as [`crate::typed::plain`] has it.
    pub also: &'static str,
    /// What CoinGecko calls a coin. Empty for what a state gives out.
    pub coin: &'static str,
}

impl Currency {
    pub fn is_coin(&self) -> bool {
        !self.coin.is_empty()
    }
}

/// What a person who has chosen nothing sees, after the currency of their own region.
pub const COMMON: [&str; 7] = ["CNY", "USD", "EUR", "JPY", "HKD", "GBP", "TWD"];
/// The coins that follow them.
pub const COMMON_COINS: [&str; 5] = ["BTC", "ETH", "SOL", "BNB", "XRP"];

/// The currencies first: an unfinished word is one of theirs before it is a coin's.
pub fn all() -> impl Iterator<Item = &'static Currency> {
    CURRENCIES.iter().chain(&COINS)
}

pub fn by_code(code: &str) -> Option<&'static Currency> {
    all().find(|c| c.code.eq_ignore_ascii_case(code))
}

const fn c(
    code: &'static str,
    name: &'static str,
    decimals: usize,
    also: &'static str,
) -> Currency {
    Currency {
        code,
        name,
        decimals,
        also,
        coin: "",
    }
}

const fn x(
    code: &'static str,
    name: &'static str,
    decimals: usize,
    coin: &'static str,
    also: &'static str,
) -> Currency {
    Currency {
        code,
        name,
        decimals,
        also,
        coin,
    }
}

/// The ones with the most in them, but for those that stand for something else. Those that are a dollar are there under the
/// names people pay with.
#[rustfmt::skip]
pub static COINS: [Currency; 24] = [
    x("BTC", "比特币", 6, "bitcoin", "₿ 大饼 bitcoin"),
    x("ETH", "以太坊", 4, "ethereum", "以太币 以太 ethereum ether"),
    x("USDT", "泰达币", 2, "tether", "₮ 泰达 tether"),
    x("BNB", "币安币", 4, "binancecoin", "币安"),
    x("SOL", "Solana", 4, "solana", "索拉纳"),
    x("XRP", "瑞波币", 2, "ripple", "瑞波 ripple"),
    x("USDC", "USDC", 2, "usd-coin", ""),
    x("DOGE", "狗狗币", 2, "dogecoin", "狗币 dogecoin"),
    x("TRX", "波场币", 2, "tron", "波场 tron"),
    x("ADA", "艾达币", 2, "cardano", "cardano"),
    x("LINK", "Chainlink", 4, "chainlink", ""),
    x("XLM", "恒星币", 2, "stellar", "stellar"),
    x("BCH", "比特币现金", 4, "bitcoin-cash", ""),
    x("LTC", "莱特币", 4, "litecoin", "litecoin"),
    x("AVAX", "雪崩币", 4, "avalanche-2", "avalanche"),
    x("DOT", "波卡", 4, "polkadot", "波卡币 polkadot"),
    x("UNI", "Uniswap", 4, "uniswap", ""),
    x("ETC", "以太经典", 4, "ethereum-classic", ""),
    x("FIL", "Filecoin", 4, "filecoin", "文件币"),
    x("ATOM", "Cosmos", 4, "cosmos", ""),
    x("AAVE", "Aave", 4, "aave", ""),
    x("XMR", "门罗币", 4, "monero", "门罗 monero"),
    x("ZEC", "大零币", 4, "zcash", "zcash"),
    x("DAI", "Dai", 2, "dai", ""),
];

/// The ones asked for most come first: that is the order in which an unfinished word is completed.
#[rustfmt::skip]
pub static CURRENCIES: [Currency; 159] = [
    c("USD", "美元", 2, "$ us$ 美金 美刀 刀 美国 dollar dollars"),
    c("CNY", "人民币", 2, "rmb cn¥ yuan 软妹币 中国"),
    c("EUR", "欧元", 2, "€ 欧 欧洲 euro euros"),
    c("JPY", "日元", 0, "jp¥ 日币 円 日本 yen"),
    c("HKD", "港币", 2, "hk$ 港元 港纸 香港"),
    c("GBP", "英镑", 2, "£ 镑 英国 pound pounds"),
    c("TWD", "新台币", 2, "nt$ nt ntd 台币 台湾"),
    c("KRW", "韩元", 0, "₩ 韩币 韩国 won"),
    c("AUD", "澳元", 2, "a$ au$ 澳币 澳大利亚元 澳大利亚 澳洲"),
    c("CAD", "加元", 2, "c$ ca$ 加币 加拿大元 加拿大"),
    c("SGD", "新加坡元", 2, "s$ sg$ 新币 坡币 新加坡"),
    c("CHF", "瑞士法郎", 2, "瑞郎 瑞士"),
    c("THB", "泰铢", 2, "฿ 泰币 泰国 baht"),
    c("MYR", "马来西亚林吉特", 2, "rm 马币 令吉 林吉特 马来西亚"),
    c("MOP", "澳门元", 2, "mop$ 澳门币 葡币 澳门"),
    c("VND", "越南盾", 0, "₫ 越南"),
    c("PHP", "菲律宾比索", 2, "₱ 菲律宾"),
    c("IDR", "印尼盾", 0, "rp 印度尼西亚盾 印尼 印度尼西亚"),
    c("INR", "印度卢比", 2, "₹ 印度 rupee rupees"),
    c("NZD", "新西兰元", 2, "nz$ 纽币 纽元 新西兰"),
    c("RUB", "俄罗斯卢布", 2, "₽ 卢布 俄罗斯 ruble rubles"),
    c("TRY", "土耳其里拉", 2, "₺ 里拉 土耳其"),
    c("AED", "阿联酋迪拉姆", 2, "迪拉姆 迪拜 阿联酋 dirham"),
    c("SEK", "瑞典克朗", 2, "瑞典"),
    c("NOK", "挪威克朗", 2, "挪威"),
    c("DKK", "丹麦克朗", 2, "丹麦"),
    c("BRL", "巴西雷亚尔", 2, "r$ 雷亚尔 巴西"),
    c("MXN", "墨西哥比索", 2, "mx$ 墨西哥"),
    c("ZAR", "南非兰特", 2, "兰特 南非"),
    c("PLN", "波兰兹罗提", 2, "兹罗提 波兰"),
    c("CNH", "离岸人民币", 2, ""),
    c("AFN", "阿富汗尼", 2, "阿富汗"),
    c("ALL", "阿尔巴尼亚列克", 2, "阿尔巴尼亚"),
    c("AMD", "亚美尼亚德拉姆", 2, "亚美尼亚"),
    c("ANG", "荷属安的列斯盾", 2, ""),
    c("AOA", "安哥拉宽扎", 2, "安哥拉"),
    c("ARS", "阿根廷比索", 2, "阿根廷"),
    c("AWG", "阿鲁巴弗罗林", 2, "阿鲁巴"),
    c("AZN", "阿塞拜疆马纳特", 2, "阿塞拜疆"),
    c("BAM", "波黑可兑换马克", 2, "波黑"),
    c("BBD", "巴巴多斯元", 2, "巴巴多斯"),
    c("BDT", "孟加拉塔卡", 2, "塔卡 孟加拉国"),
    c("BHD", "巴林第纳尔", 3, "巴林"),
    c("BIF", "布隆迪法郎", 0, "布隆迪"),
    c("BMD", "百慕大元", 2, "百慕大"),
    c("BND", "文莱元", 2, "文莱"),
    c("BOB", "玻利维亚诺", 2, "玻利维亚"),
    c("BSD", "巴哈马元", 2, "巴哈马"),
    c("BTN", "不丹努尔特鲁姆", 2, "不丹"),
    c("BWP", "博茨瓦纳普拉", 2, "博茨瓦纳"),
    c("BYN", "白俄罗斯卢布", 2, "白俄罗斯"),
    c("BZD", "伯利兹元", 2, "伯利兹"),
    c("CDF", "刚果法郎", 2, "刚果"),
    c("CLP", "智利比索", 0, "智利"),
    c("COP", "哥伦比亚比索", 0, "哥伦比亚"),
    c("CRC", "哥斯达黎加科朗", 2, "哥斯达黎加"),
    c("CUP", "古巴比索", 2, "古巴"),
    c("CVE", "佛得角埃斯库多", 2, "佛得角"),
    c("CZK", "捷克克朗", 2, "捷克"),
    c("DJF", "吉布提法郎", 0, "吉布提"),
    c("DOP", "多米尼加比索", 2, "多米尼加"),
    c("DZD", "阿尔及利亚第纳尔", 2, "阿尔及利亚"),
    c("EGP", "埃及镑", 2, "埃及"),
    c("ERN", "厄立特里亚纳克法", 2, "厄立特里亚"),
    c("ETB", "埃塞俄比亚比尔", 2, "埃塞俄比亚"),
    c("FJD", "斐济元", 2, "斐济"),
    c("FKP", "福克兰群岛镑", 2, ""),
    c("GEL", "格鲁吉亚拉里", 2, "格鲁吉亚"),
    c("GGP", "根西岛镑", 2, ""),
    c("GHS", "加纳塞地", 2, "加纳"),
    c("GIP", "直布罗陀镑", 2, "直布罗陀"),
    c("GMD", "冈比亚达拉西", 2, "冈比亚"),
    c("GNF", "几内亚法郎", 0, "几内亚"),
    c("GTQ", "危地马拉格查尔", 2, "危地马拉"),
    c("GYD", "圭亚那元", 2, "圭亚那"),
    c("HNL", "洪都拉斯伦皮拉", 2, "洪都拉斯"),
    c("HTG", "海地古德", 2, "海地"),
    c("HUF", "匈牙利福林", 0, "福林 匈牙利"),
    c("ILS", "以色列新谢克尔", 2, "₪ 谢克尔 以色列"),
    c("IMP", "马恩岛镑", 2, ""),
    c("IQD", "伊拉克第纳尔", 0, "伊拉克"),
    c("IRR", "伊朗里亚尔", 0, "伊朗"),
    c("ISK", "冰岛克朗", 0, "冰岛"),
    c("JEP", "泽西岛镑", 2, ""),
    c("JMD", "牙买加元", 2, "牙买加"),
    c("JOD", "约旦第纳尔", 3, "约旦"),
    c("KES", "肯尼亚先令", 2, "肯尼亚"),
    c("KGS", "吉尔吉斯斯坦索姆", 2, "吉尔吉斯斯坦"),
    c("KHR", "柬埔寨瑞尔", 0, "瑞尔 柬埔寨"),
    c("KMF", "科摩罗法郎", 0, "科摩罗"),
    c("KPW", "朝鲜元", 0, "朝鲜"),
    c("KWD", "科威特第纳尔", 3, "科威特"),
    c("KYD", "开曼群岛元", 2, "开曼"),
    c("KZT", "哈萨克斯坦坚戈", 2, "坚戈 哈萨克斯坦"),
    c("LAK", "老挝基普", 0, "基普 老挝"),
    c("LBP", "黎巴嫩镑", 0, "黎巴嫩"),
    c("LKR", "斯里兰卡卢比", 2, "斯里兰卡"),
    c("LRD", "利比里亚元", 2, "利比里亚"),
    c("LSL", "莱索托洛蒂", 2, "莱索托"),
    c("LYD", "利比亚第纳尔", 3, "利比亚"),
    c("MAD", "摩洛哥迪拉姆", 2, "摩洛哥"),
    c("MDL", "摩尔多瓦列伊", 2, "摩尔多瓦"),
    c("MGA", "马达加斯加阿里亚里", 0, "马达加斯加"),
    c("MKD", "北马其顿第纳尔", 2, "北马其顿"),
    c("MMK", "缅甸元", 0, "缅币 缅甸"),
    c("MNT", "蒙古图格里克", 0, "蒙古"),
    c("MRU", "毛里塔尼亚乌吉亚", 2, "毛里塔尼亚"),
    c("MUR", "毛里求斯卢比", 2, "毛里求斯"),
    c("MVR", "马尔代夫拉菲亚", 2, "马尔代夫"),
    c("MWK", "马拉维克瓦查", 2, "马拉维"),
    c("MZN", "莫桑比克梅蒂卡尔", 2, "莫桑比克"),
    c("NAD", "纳米比亚元", 2, "纳米比亚"),
    c("NGN", "尼日利亚奈拉", 2, "₦ 奈拉 尼日利亚"),
    c("NIO", "尼加拉瓜科多巴", 2, "尼加拉瓜"),
    c("NPR", "尼泊尔卢比", 2, "尼泊尔"),
    c("OMR", "阿曼里亚尔", 3, "阿曼"),
    c("PAB", "巴拿马巴波亚", 2, "巴拿马"),
    c("PEN", "秘鲁索尔", 2, "秘鲁"),
    c("PGK", "巴布亚新几内亚基那", 2, "巴布亚新几内亚"),
    c("PKR", "巴基斯坦卢比", 2, "巴基斯坦"),
    c("PYG", "巴拉圭瓜拉尼", 0, "巴拉圭"),
    c("QAR", "卡塔尔里亚尔", 2, "卡塔尔"),
    c("RON", "罗马尼亚列伊", 2, "罗马尼亚"),
    c("RSD", "塞尔维亚第纳尔", 2, "塞尔维亚"),
    c("RWF", "卢旺达法郎", 0, "卢旺达"),
    c("SAR", "沙特里亚尔", 2, "沙特"),
    c("SBD", "所罗门群岛元", 2, "所罗门群岛"),
    c("SCR", "塞舌尔卢比", 2, "塞舌尔"),
    c("SDG", "苏丹镑", 2, "苏丹"),
    c("SHP", "圣赫勒拿镑", 2, ""),
    c("SLE", "塞拉利昂利昂", 2, "塞拉利昂"),
    c("SOS", "索马里先令", 0, "索马里"),
    c("SRD", "苏里南元", 2, "苏里南"),
    c("SSP", "南苏丹镑", 2, "南苏丹"),
    c("STN", "圣多美和普林西比多布拉", 2, ""),
    c("SVC", "萨尔瓦多科朗", 2, "萨尔瓦多"),
    c("SYP", "叙利亚镑", 0, "叙利亚"),
    c("SZL", "斯威士兰里兰吉尼", 2, "斯威士兰"),
    c("TJS", "塔吉克斯坦索莫尼", 2, "塔吉克斯坦"),
    c("TMT", "土库曼斯坦马纳特", 2, "土库曼斯坦"),
    c("TND", "突尼斯第纳尔", 3, "突尼斯"),
    c("TOP", "汤加潘加", 2, "汤加"),
    c("TTD", "特立尼达和多巴哥元", 2, ""),
    c("TZS", "坦桑尼亚先令", 0, "坦桑尼亚"),
    c("UAH", "乌克兰格里夫纳", 2, "₴ 乌克兰"),
    c("UGX", "乌干达先令", 0, "乌干达"),
    c("UYU", "乌拉圭比索", 2, "乌拉圭"),
    c("UZS", "乌兹别克斯坦苏姆", 0, "乌兹别克斯坦"),
    c("VES", "委内瑞拉玻利瓦尔", 2, "委内瑞拉"),
    c("VUV", "瓦努阿图瓦图", 0, "瓦努阿图"),
    c("WST", "萨摩亚塔拉", 2, "萨摩亚"),
    c("XAF", "中非法郎", 0, ""),
    c("XCD", "东加勒比元", 2, ""),
    c("XCG", "加勒比盾", 2, ""),
    c("XOF", "西非法郎", 0, ""),
    c("XPF", "太平洋法郎", 0, ""),
    c("YER", "也门里亚尔", 0, "也门"),
    c("ZMW", "赞比亚克瓦查", 2, "赞比亚"),
    c("ZWG", "津巴布韦金元", 2, "津巴布韦"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::typed::plain;

    #[test]
    fn every_name_is_one_currencys_and_as_it_is_looked_for() {
        let mut seen = Vec::new();
        for c in all() {
            let length = if c.is_coin() { 3..=4 } else { 3..=3 };
            assert!(length.contains(&c.code.len()));
            assert!(c.code.bytes().all(|b| b.is_ascii_uppercase()));
            let code = c.code.to_lowercase();
            let name = plain(c.name);
            // A coin may be called by its code.
            let name = Some(name.as_str()).filter(|n| *n != code);
            for word in c.also.split_whitespace().chain(name).chain([&*code]) {
                assert_eq!(plain(word), word, "{}", c.code);
                assert!(!seen.contains(&word.to_string()), "{word} is there twice");
                seen.push(word.to_string());
            }
        }
        assert!(COMMON.iter().all(|c| !by_code(c).unwrap().is_coin()));
        assert!(COMMON_COINS.iter().all(|c| by_code(c).unwrap().is_coin()));
    }
}
