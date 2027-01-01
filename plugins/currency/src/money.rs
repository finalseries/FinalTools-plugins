//! The currencies and the coins: their codes, what they are called and how many decimals their amounts are written with.

use lang::{Lang, Text};

#[derive(Debug, PartialEq, Eq)]
pub struct Currency {
    /// As ISO 4217 has it.
    pub code: &'static str,
    pub name: Text,
    /// As prices are written, which for some is fewer than ISO 4217 allows.
    pub decimals: usize,
    /// What else it is called, apart by spaces, as [`crate::typed::plain`] has it.
    pub also: &'static str,
    /// What else people who write English call it, mostly after who pays with it, as [`crate::typed::plain`] has it: words
    /// that its English name does not begin with, apart by `, `.
    pub places: &'static str,
    /// What CoinGecko calls a coin. Empty for what a state gives out.
    pub coin: &'static str,
}

impl Currency {
    pub fn is_coin(&self) -> bool {
        !self.coin.is_empty()
    }

    /// Its name after the amount that is written so. English has another one for what is not 1: `100 US Dollars`.
    pub fn of(&self, amount: &str) -> String {
        let [chinese, english] = self.name.both();
        match lang::current() {
            Lang::En if amount != "1" && !self.is_coin() => several(english),
            Lang::En => english.into(),
            Lang::Zh => chinese.into(),
        }
    }
}

/// An English name for several of them, as CLDR has it.
fn several(name: &str) -> String {
    let (before, last) = name.rsplit_once(' ').unwrap_or(("", name));
    let last = match last {
        "Yen" | "Yuan" | "Won" | "Baht" | "Ringgit" | "Rupiah" | "Dong" | "Rand" | "Lira"
        | "Kina" | "Tala" | "Vatu" | "Paʻanga" | "Gold" => last.into(),
        "Krona" => "Kronor".into(),
        "Króna" => "Krónur".into(),
        "Krone" => "Kroner".into(),
        "Leu" => "Lei".into(),
        "Sol" => "Soles".into(),
        "Denar" => "Denari".into(),
        "Lilangeni" => "Emalangeni".into(),
        last => format!("{last}s"),
    };
    format!("{before} {last}").trim_start().into()
}

/// What a person who has chosen nothing sees, after the currency of their own region.
pub const COMMON: [&str; 7] = ["CNY", "USD", "EUR", "JPY", "HKD", "GBP", "TWD"];
/// The same for one whose FinalTools is in English.
pub const COMMON_ENGLISH: [&str; 7] = ["USD", "EUR", "GBP", "JPY", "CAD", "AUD", "CNY"];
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
    zh: &'static str,
    en: &'static str,
    decimals: usize,
    also: &'static str,
    places: &'static str,
) -> Currency {
    Currency {
        code,
        name: Text::new(zh, en),
        decimals,
        also,
        places,
        coin: "",
    }
}

const fn x(
    code: &'static str,
    zh: &'static str,
    en: &'static str,
    decimals: usize,
    coin: &'static str,
    also: &'static str,
    places: &'static str,
) -> Currency {
    Currency {
        code,
        name: Text::new(zh, en),
        decimals,
        also,
        places,
        coin,
    }
}

/// The ones with the most in them, but for those that stand for something else. Those that are a dollar are there under the
/// names people pay with.
// One language: each has its English name beside the Chinese one, and the rest of a line is what may be typed.
#[rustfmt::skip]
pub static COINS: [Currency; 24] = [
    x("BTC", "比特币", "Bitcoin", 6, "bitcoin", "₿ 大饼 bitcoins", ""),
    x("ETH", "以太坊", "Ethereum", 4, "ethereum", "以太币 以太 ether", ""),
    x("USDT", "泰达币", "Tether", 2, "tether", "₮ 泰达", ""),
    x("BNB", "币安币", "BNB", 4, "binancecoin", "币安", "binance"),
    x("SOL", "Solana", "Solana", 4, "solana", "索拉纳", ""),
    x("XRP", "瑞波币", "XRP", 2, "ripple", "瑞波 ripple", ""),
    x("USDC", "USDC", "USDC", 2, "usd-coin", "", ""),
    x("DOGE", "狗狗币", "Dogecoin", 2, "dogecoin", "狗币", ""),
    x("TRX", "波场币", "TRON", 2, "tron", "波场", ""),
    x("ADA", "艾达币", "Cardano", 2, "cardano", "", ""),
    x("LINK", "Chainlink", "Chainlink", 4, "chainlink", "", ""),
    x("XLM", "恒星币", "Stellar", 2, "stellar", "", ""),
    x("BCH", "比特币现金", "Bitcoin Cash", 4, "bitcoin-cash", "", ""),
    x("LTC", "莱特币", "Litecoin", 4, "litecoin", "", ""),
    x("AVAX", "雪崩币", "Avalanche", 4, "avalanche-2", "", ""),
    x("DOT", "波卡", "Polkadot", 4, "polkadot", "波卡币", ""),
    x("UNI", "Uniswap", "Uniswap", 4, "uniswap", "", ""),
    x("ETC", "以太经典", "Ethereum Classic", 4, "ethereum-classic", "", ""),
    x("FIL", "Filecoin", "Filecoin", 4, "filecoin", "文件币", ""),
    x("ATOM", "Cosmos", "Cosmos", 4, "cosmos", "", ""),
    x("AAVE", "Aave", "Aave", 4, "aave", "", ""),
    x("XMR", "门罗币", "Monero", 4, "monero", "门罗", ""),
    x("ZEC", "大零币", "Zcash", 4, "zcash", "", ""),
    x("DAI", "Dai", "Dai", 2, "dai", "", ""),
];

/// The ones asked for most come first: that is the order in which an unfinished word is completed.
// One language: each has its English name beside the Chinese one, and the rest of a line is what may be typed.
#[rustfmt::skip]
pub static CURRENCIES: [Currency; 159] = [
    c("USD", "美元", "US Dollar", 2, "$ us$ 美金 美刀 刀 美国 dollar dollars", "america, american, usa, united states, buck, bucks"),
    c("CNY", "人民币", "Chinese Yuan", 2, "rmb cn¥ yuan 软妹币 中国", "china, renminbi"),
    c("EUR", "欧元", "Euro", 2, "€ 欧 欧洲 euros", "europe, european"),
    c("JPY", "日元", "Japanese Yen", 0, "jp¥ 日币 円 日本 yen", ""),
    c("HKD", "港币", "Hong Kong Dollar", 2, "hk$ 港元 港纸 香港", "hongkong"),
    c("GBP", "英镑", "British Pound", 2, "£ 镑 英国 pound pounds", "uk, britain, united kingdom, england, sterling, quid"),
    c("TWD", "新台币", "New Taiwan Dollar", 2, "nt$ nt ntd 台币 台湾", "taiwan, taiwanese"),
    c("KRW", "韩元", "South Korean Won", 0, "₩ 韩币 韩国 won", "korea, korean"),
    c("AUD", "澳元", "Australian Dollar", 2, "a$ au$ 澳币 澳大利亚元 澳大利亚 澳洲", "aussie"),
    c("CAD", "加元", "Canadian Dollar", 2, "c$ ca$ 加币 加拿大元 加拿大", "canada"),
    c("SGD", "新加坡元", "Singapore Dollar", 2, "s$ sg$ 新币 坡币 新加坡", ""),
    c("CHF", "瑞士法郎", "Swiss Franc", 2, "瑞郎 瑞士", "switzerland"),
    c("THB", "泰铢", "Thai Baht", 2, "฿ 泰币 泰国 baht", "thailand"),
    c("MYR", "马来西亚林吉特", "Malaysian Ringgit", 2, "rm 马币 令吉 林吉特 马来西亚", ""),
    c("MOP", "澳门元", "Macanese Pataca", 2, "mop$ 澳门币 葡币 澳门", "macau, macao"),
    c("VND", "越南盾", "Vietnamese Dong", 0, "₫ 越南", ""),
    c("PHP", "菲律宾比索", "Philippine Peso", 2, "₱ 菲律宾", "philippines, filipino"),
    c("IDR", "印尼盾", "Indonesian Rupiah", 0, "rp 印度尼西亚盾 印尼 印度尼西亚", ""),
    c("INR", "印度卢比", "Indian Rupee", 2, "₹ 印度 rupee rupees", ""),
    c("NZD", "新西兰元", "New Zealand Dollar", 2, "nz$ 纽币 纽元 新西兰", "kiwi"),
    c("RUB", "俄罗斯卢布", "Russian Ruble", 2, "₽ 卢布 俄罗斯 ruble rubles", "rouble, roubles"),
    c("TRY", "土耳其里拉", "Turkish Lira", 2, "₺ 里拉 土耳其", "turkey, turkiye"),
    c("AED", "阿联酋迪拉姆", "UAE Dirham", 2, "迪拉姆 迪拜 阿联酋 dirham", "united arab emirates, emirates, emirati, dubai"),
    c("SEK", "瑞典克朗", "Swedish Krona", 2, "瑞典", "sweden"),
    c("NOK", "挪威克朗", "Norwegian Krone", 2, "挪威", "norway"),
    c("DKK", "丹麦克朗", "Danish Krone", 2, "丹麦", "denmark"),
    c("BRL", "巴西雷亚尔", "Brazilian Real", 2, "r$ 雷亚尔 巴西", ""),
    c("MXN", "墨西哥比索", "Mexican Peso", 2, "mx$ 墨西哥", "mexico"),
    c("ZAR", "南非兰特", "South African Rand", 2, "兰特 南非", ""),
    c("PLN", "波兰兹罗提", "Polish Zloty", 2, "兹罗提 波兰", "poland"),
    c("CNH", "离岸人民币", "Offshore Yuan", 2, "", "offshore chinese yuan"),
    c("AFN", "阿富汗尼", "Afghan Afghani", 2, "阿富汗", "afghanistan"),
    c("ALL", "阿尔巴尼亚列克", "Albanian Lek", 2, "阿尔巴尼亚", ""),
    c("AMD", "亚美尼亚德拉姆", "Armenian Dram", 2, "亚美尼亚", ""),
    c("ANG", "荷属安的列斯盾", "Netherlands Antillean Guilder", 2, "", ""),
    c("AOA", "安哥拉宽扎", "Angolan Kwanza", 2, "安哥拉", ""),
    c("ARS", "阿根廷比索", "Argentine Peso", 2, "阿根廷", "argentina, argentinian"),
    c("AWG", "阿鲁巴弗罗林", "Aruban Florin", 2, "阿鲁巴", ""),
    c("AZN", "阿塞拜疆马纳特", "Azerbaijani Manat", 2, "阿塞拜疆", ""),
    c("BAM", "波黑可兑换马克", "Bosnia-Herzegovina Convertible Mark", 2, "波黑", "bosnia and herzegovina, bosnian"),
    c("BBD", "巴巴多斯元", "Barbadian Dollar", 2, "巴巴多斯", "barbados"),
    c("BDT", "孟加拉塔卡", "Bangladeshi Taka", 2, "塔卡 孟加拉国", ""),
    c("BHD", "巴林第纳尔", "Bahraini Dinar", 3, "巴林", ""),
    c("BIF", "布隆迪法郎", "Burundian Franc", 0, "布隆迪", ""),
    c("BMD", "百慕大元", "Bermudan Dollar", 2, "百慕大", ""),
    c("BND", "文莱元", "Brunei Dollar", 2, "文莱", ""),
    c("BOB", "玻利维亚诺", "Bolivian Boliviano", 2, "玻利维亚", ""),
    c("BSD", "巴哈马元", "Bahamian Dollar", 2, "巴哈马", "bahamas"),
    c("BTN", "不丹努尔特鲁姆", "Bhutanese Ngultrum", 2, "不丹", ""),
    c("BWP", "博茨瓦纳普拉", "Botswanan Pula", 2, "博茨瓦纳", ""),
    c("BYN", "白俄罗斯卢布", "Belarusian Ruble", 2, "白俄罗斯", ""),
    c("BZD", "伯利兹元", "Belize Dollar", 2, "伯利兹", ""),
    c("CDF", "刚果法郎", "Congolese Franc", 2, "刚果", ""),
    c("CLP", "智利比索", "Chilean Peso", 0, "智利", ""),
    c("COP", "哥伦比亚比索", "Colombian Peso", 0, "哥伦比亚", ""),
    c("CRC", "哥斯达黎加科朗", "Costa Rican Colón", 2, "哥斯达黎加", ""),
    c("CUP", "古巴比索", "Cuban Peso", 2, "古巴", ""),
    c("CVE", "佛得角埃斯库多", "Cape Verdean Escudo", 2, "佛得角", ""),
    c("CZK", "捷克克朗", "Czech Koruna", 2, "捷克", "czechia, czech republic"),
    c("DJF", "吉布提法郎", "Djiboutian Franc", 0, "吉布提", ""),
    c("DOP", "多米尼加比索", "Dominican Peso", 2, "多米尼加", "dominican republic"),
    c("DZD", "阿尔及利亚第纳尔", "Algerian Dinar", 2, "阿尔及利亚", ""),
    c("EGP", "埃及镑", "Egyptian Pound", 2, "埃及", ""),
    c("ERN", "厄立特里亚纳克法", "Eritrean Nakfa", 2, "厄立特里亚", ""),
    c("ETB", "埃塞俄比亚比尔", "Ethiopian Birr", 2, "埃塞俄比亚", ""),
    c("FJD", "斐济元", "Fijian Dollar", 2, "斐济", ""),
    c("FKP", "福克兰群岛镑", "Falkland Islands Pound", 2, "", ""),
    c("GEL", "格鲁吉亚拉里", "Georgian Lari", 2, "格鲁吉亚", ""),
    c("GGP", "根西岛镑", "Guernsey Pound", 2, "", ""),
    c("GHS", "加纳塞地", "Ghanaian Cedi", 2, "加纳", ""),
    c("GIP", "直布罗陀镑", "Gibraltar Pound", 2, "直布罗陀", ""),
    c("GMD", "冈比亚达拉西", "Gambian Dalasi", 2, "冈比亚", ""),
    c("GNF", "几内亚法郎", "Guinean Franc", 0, "几内亚", ""),
    c("GTQ", "危地马拉格查尔", "Guatemalan Quetzal", 2, "危地马拉", ""),
    c("GYD", "圭亚那元", "Guyanese Dollar", 2, "圭亚那", "guyana"),
    c("HNL", "洪都拉斯伦皮拉", "Honduran Lempira", 2, "洪都拉斯", "honduras"),
    c("HTG", "海地古德", "Haitian Gourde", 2, "海地", ""),
    c("HUF", "匈牙利福林", "Hungarian Forint", 0, "福林 匈牙利", "hungary"),
    c("ILS", "以色列新谢克尔", "Israeli New Shekel", 2, "₪ 谢克尔 以色列", ""),
    c("IMP", "马恩岛镑", "Isle of Man Pound", 2, "", "manx"),
    c("IQD", "伊拉克第纳尔", "Iraqi Dinar", 0, "伊拉克", ""),
    c("IRR", "伊朗里亚尔", "Iranian Rial", 0, "伊朗", ""),
    c("ISK", "冰岛克朗", "Icelandic Króna", 0, "冰岛", ""),
    c("JEP", "泽西岛镑", "Jersey Pound", 2, "", ""),
    c("JMD", "牙买加元", "Jamaican Dollar", 2, "牙买加", ""),
    c("JOD", "约旦第纳尔", "Jordanian Dinar", 3, "约旦", ""),
    c("KES", "肯尼亚先令", "Kenyan Shilling", 2, "肯尼亚", ""),
    c("KGS", "吉尔吉斯斯坦索姆", "Kyrgyzstani Som", 2, "吉尔吉斯斯坦", ""),
    c("KHR", "柬埔寨瑞尔", "Cambodian Riel", 0, "瑞尔 柬埔寨", ""),
    c("KMF", "科摩罗法郎", "Comorian Franc", 0, "科摩罗", "comoros"),
    c("KPW", "朝鲜元", "North Korean Won", 0, "朝鲜", ""),
    c("KWD", "科威特第纳尔", "Kuwaiti Dinar", 3, "科威特", ""),
    c("KYD", "开曼群岛元", "Cayman Islands Dollar", 2, "开曼", ""),
    c("KZT", "哈萨克斯坦坚戈", "Kazakhstani Tenge", 2, "坚戈 哈萨克斯坦", ""),
    c("LAK", "老挝基普", "Laotian Kip", 0, "基普 老挝", "laos"),
    c("LBP", "黎巴嫩镑", "Lebanese Pound", 0, "黎巴嫩", "lebanon"),
    c("LKR", "斯里兰卡卢比", "Sri Lankan Rupee", 2, "斯里兰卡", ""),
    c("LRD", "利比里亚元", "Liberian Dollar", 2, "利比里亚", ""),
    c("LSL", "莱索托洛蒂", "Lesotho Loti", 2, "莱索托", ""),
    c("LYD", "利比亚第纳尔", "Libyan Dinar", 3, "利比亚", ""),
    c("MAD", "摩洛哥迪拉姆", "Moroccan Dirham", 2, "摩洛哥", "morocco"),
    c("MDL", "摩尔多瓦列伊", "Moldovan Leu", 2, "摩尔多瓦", ""),
    c("MGA", "马达加斯加阿里亚里", "Malagasy Ariary", 0, "马达加斯加", "madagascar"),
    c("MKD", "北马其顿第纳尔", "Macedonian Denar", 2, "北马其顿", "north macedonia"),
    c("MMK", "缅甸元", "Myanmar Kyat", 0, "缅币 缅甸", "burma, burmese"),
    c("MNT", "蒙古图格里克", "Mongolian Tugrik", 0, "蒙古", ""),
    c("MRU", "毛里塔尼亚乌吉亚", "Mauritanian Ouguiya", 2, "毛里塔尼亚", ""),
    c("MUR", "毛里求斯卢比", "Mauritian Rupee", 2, "毛里求斯", "mauritius"),
    c("MVR", "马尔代夫拉菲亚", "Maldivian Rufiyaa", 2, "马尔代夫", "maldives"),
    c("MWK", "马拉维克瓦查", "Malawian Kwacha", 2, "马拉维", ""),
    c("MZN", "莫桑比克梅蒂卡尔", "Mozambican Metical", 2, "莫桑比克", "mozambique"),
    c("NAD", "纳米比亚元", "Namibian Dollar", 2, "纳米比亚", ""),
    c("NGN", "尼日利亚奈拉", "Nigerian Naira", 2, "₦ 奈拉 尼日利亚", ""),
    c("NIO", "尼加拉瓜科多巴", "Nicaraguan Córdoba", 2, "尼加拉瓜", ""),
    c("NPR", "尼泊尔卢比", "Nepalese Rupee", 2, "尼泊尔", ""),
    c("OMR", "阿曼里亚尔", "Omani Rial", 3, "阿曼", ""),
    c("PAB", "巴拿马巴波亚", "Panamanian Balboa", 2, "巴拿马", ""),
    c("PEN", "秘鲁索尔", "Peruvian Sol", 2, "秘鲁", ""),
    c("PGK", "巴布亚新几内亚基那", "Papua New Guinean Kina", 2, "巴布亚新几内亚", ""),
    c("PKR", "巴基斯坦卢比", "Pakistani Rupee", 2, "巴基斯坦", ""),
    c("PYG", "巴拉圭瓜拉尼", "Paraguayan Guarani", 0, "巴拉圭", ""),
    c("QAR", "卡塔尔里亚尔", "Qatari Riyal", 2, "卡塔尔", ""),
    c("RON", "罗马尼亚列伊", "Romanian Leu", 2, "罗马尼亚", ""),
    c("RSD", "塞尔维亚第纳尔", "Serbian Dinar", 2, "塞尔维亚", ""),
    c("RWF", "卢旺达法郎", "Rwandan Franc", 0, "卢旺达", ""),
    c("SAR", "沙特里亚尔", "Saudi Riyal", 2, "沙特", "saudi arabia, saudi arabian"),
    c("SBD", "所罗门群岛元", "Solomon Islands Dollar", 2, "所罗门群岛", ""),
    c("SCR", "塞舌尔卢比", "Seychellois Rupee", 2, "塞舌尔", "seychelles"),
    c("SDG", "苏丹镑", "Sudanese Pound", 2, "苏丹", ""),
    c("SHP", "圣赫勒拿镑", "Saint Helena Pound", 2, "", "st helena"),
    c("SLE", "塞拉利昂利昂", "Sierra Leonean Leone", 2, "塞拉利昂", ""),
    c("SOS", "索马里先令", "Somali Shilling", 0, "索马里", "somalia"),
    c("SRD", "苏里南元", "Surinamese Dollar", 2, "苏里南", ""),
    c("SSP", "南苏丹镑", "South Sudanese Pound", 2, "南苏丹", ""),
    c("STN", "圣多美和普林西比多布拉", "São Tomé & Príncipe Dobra", 2, "", ""),
    c("SVC", "萨尔瓦多科朗", "Salvadoran Colón", 2, "萨尔瓦多", "el salvador"),
    c("SYP", "叙利亚镑", "Syrian Pound", 0, "叙利亚", ""),
    c("SZL", "斯威士兰里兰吉尼", "Swazi Lilangeni", 2, "斯威士兰", "eswatini, swaziland"),
    c("TJS", "塔吉克斯坦索莫尼", "Tajikistani Somoni", 2, "塔吉克斯坦", ""),
    c("TMT", "土库曼斯坦马纳特", "Turkmenistani Manat", 2, "土库曼斯坦", ""),
    c("TND", "突尼斯第纳尔", "Tunisian Dinar", 3, "突尼斯", ""),
    c("TOP", "汤加潘加", "Tongan Paʻanga", 2, "汤加", ""),
    c("TTD", "特立尼达和多巴哥元", "Trinidad & Tobago Dollar", 2, "", "tobago"),
    c("TZS", "坦桑尼亚先令", "Tanzanian Shilling", 0, "坦桑尼亚", ""),
    c("UAH", "乌克兰格里夫纳", "Ukrainian Hryvnia", 2, "₴ 乌克兰", "ukraine"),
    c("UGX", "乌干达先令", "Ugandan Shilling", 0, "乌干达", ""),
    c("UYU", "乌拉圭比索", "Uruguayan Peso", 2, "乌拉圭", ""),
    c("UZS", "乌兹别克斯坦苏姆", "Uzbekistani Som", 0, "乌兹别克斯坦", ""),
    c("VES", "委内瑞拉玻利瓦尔", "Venezuelan Bolívar", 2, "委内瑞拉", ""),
    c("VUV", "瓦努阿图瓦图", "Vanuatu Vatu", 0, "瓦努阿图", ""),
    c("WST", "萨摩亚塔拉", "Samoan Tala", 2, "萨摩亚", ""),
    c("XAF", "中非法郎", "Central African CFA Franc", 0, "", ""),
    c("XCD", "东加勒比元", "East Caribbean Dollar", 2, "", ""),
    c("XCG", "加勒比盾", "Caribbean Guilder", 2, "", ""),
    c("XOF", "西非法郎", "West African CFA Franc", 0, "", ""),
    c("XPF", "太平洋法郎", "CFP Franc", 0, "", ""),
    c("YER", "也门里亚尔", "Yemeni Rial", 0, "也门", ""),
    c("ZMW", "赞比亚克瓦查", "Zambian Kwacha", 2, "赞比亚", ""),
    c("ZWG", "津巴布韦金元", "Zimbabwean Gold", 2, "津巴布韦", ""),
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
            let [zh, en] = c.name.both().map(plain);
            // A coin may be called by its code, or the same in both languages.
            let zh = Some(zh).filter(|zh| *zh != code && *zh != en);
            let en = Some(en).filter(|en| *en != code);
            let places = c.places.split(", ").filter(|p| !p.is_empty());
            let words = c.also.split_whitespace().chain(places);
            let words = words.chain([&*code]).map(String::from);
            for word in words.chain(zh).chain(en) {
                assert_eq!(plain(&word), word, "{}", c.code);
                assert!(!seen.contains(&word), "{word} is there twice");
                seen.push(word);
            }
        }
        let mut common = COMMON.iter().chain(&COMMON_ENGLISH);
        assert!(common.all(|c| !by_code(c).unwrap().is_coin()));
        assert!(COMMON_COINS.iter().all(|c| by_code(c).unwrap().is_coin()));
    }

    #[test]
    fn a_name_stands_after_its_amount() {
        let of = |code: &str, amount: &str| by_code(code).unwrap().of(amount);
        assert_eq!(of("USD", "100"), "美元");
        lang::with(Lang::En, || {
            assert_eq!(of("USD", "1"), "US Dollar");
            assert_eq!(of("USD", "1.00"), "US Dollars");
            assert_eq!(of("EUR", "5"), "Euros");
            assert_eq!(of("JPY", "100"), "Japanese Yen");
            assert_eq!(of("SEK", "20"), "Swedish Kronor");
            assert_eq!(of("RON", "20"), "Romanian Lei");
            assert_eq!(of("BTC", "0.5"), "Bitcoin");
        });
        for c in all() {
            let en = c.name.both()[1];
            assert!(!lang::has_chinese(en), "{}", c.code);
        }
    }
}
