//! The makers behind the three letters in an EDID, as they are registered (<https://uefi.org/PNP_ID_List>), and their
//! logos (`logos/`, `LICENSE-simple-icons`), each drawn for the dark and for the light theme.

use lang::trf;

/// The letters, the name, and the number of the logo in [`LOGOS`], if there is one.
const MAKERS: &[(&str, &str, Option<u32>)] = &[
    ("ACI", "ASUS", Some(4)),
    ("ACR", "Acer", Some(1)),
    ("AOC", "AOC", None),
    ("APP", "Apple", Some(3)),
    ("AUS", "ASUS", Some(4)),
    ("BNQ", "BenQ", None),
    ("CRM", "Corsair", Some(5)),
    ("DEL", "Dell", Some(6)),
    ("ENC", "EIZO", None),
    ("FUS", "Fujitsu", Some(7)),
    ("GBT", "Gigabyte", None),
    ("GSM", "LG", Some(12)),
    ("HEC", "Hisense", None),
    ("HKC", "HKC", None),
    ("HNM", "Honor", Some(8)),
    ("HPN", "HP", Some(9)),
    ("HWP", "HP", Some(9)),
    ("HWV", "Huawei", Some(10)),
    ("IVM", "iiyama", None),
    ("LEN", "Lenovo", Some(11)),
    ("LGD", "LG", Some(12)),
    ("MEI", "Panasonic", Some(15)),
    ("MSI", "MSI", Some(13)),
    ("NEC", "NEC", Some(14)),
    ("PHL", "Philips", None),
    ("RZR", "Razer", Some(16)),
    ("SAM", "Samsung", Some(17)),
    ("SHP", "Sharp", None),
    ("SKG", "KTC", None),
    ("SKW", "Skyworth", None),
    ("SNY", "Sony", Some(18)),
    ("TCL", "TCL", None),
    ("TSB", "Toshiba", Some(19)),
    ("VSC", "ViewSonic", None),
    // Its televisions say this, which is not registered.
    ("XMD", "Xiaomi", Some(20)),
    ("XMI", "Xiaomi", Some(20)),
];

/// The sign for a monitor whose maker has no logo here.
pub const PLAIN: u32 = 0;

macro_rules! logos {
    ($($name:literal),*) => {
        [$((
            include_bytes!(concat!("../logos/", $name, "-dark.png")),
            include_bytes!(concat!("../logos/", $name, "-light.png")),
        )),*]
    };
}

/// PNG files, for the dark theme and for the light one.
const LOGOS: [(&[u8], &[u8]); 21] = logos![
    "monitor",
    "acer",
    "alienware",
    "apple",
    "asus",
    "corsair",
    "dell",
    "fujitsu",
    "honor",
    "hp",
    "huawei",
    "lenovo",
    "lg",
    "msi",
    "nec",
    "panasonic",
    "razer",
    "samsung",
    "sony",
    "toshiba",
    "xiaomi"
];

/// The logos that are the maker's name in letters that can be read at the size of a line.
const WORDS: [u32; 10] = [1, 4, 8, 11, 12, 14, 15, 17, 18, 19];

/// Dell's own brand, which only its models' names tell.
const ALIENWARE: u32 = 2;

fn of(code: &str) -> Option<(&'static str, Option<u32>)> {
    let found = MAKERS.iter().find(|m| m.0 == code)?;
    Some((found.1, found.2))
}

/// The number of the logo for a monitor of this maker, by the name it is shown with.
pub fn logo(code: Option<&str>, name: Option<&str>) -> u32 {
    if name.is_some_and(|n| n.contains("Alienware") || n.starts_with("Dell AW")) {
        return ALIENWARE;
    }
    code.and_then(of).and_then(|m| m.1).unwrap_or(PLAIN)
}

/// The name to show beside the logo: without the maker, where the logo says it.
pub fn beside(logo: u32, name: &str) -> &str {
    let says = |maker: &str| MAKERS.iter().any(|m| m.1 == maker && m.2 == Some(logo));
    match name.split_once(' ') {
        Some((maker, model)) if WORDS.contains(&logo) && says(maker) => model,
        _ => name,
    }
}

pub fn picture(logo: u32, dark: bool) -> &'static [u8] {
    let (on_dark, on_light) = LOGOS[logo as usize % LOGOS.len()];
    if dark {
        on_dark
    } else {
        on_light
    }
}

/// The maker and the model, the maker once: many monitors have it in the model's name already.
pub fn name(code: Option<&str>, model: Option<&str>) -> Option<String> {
    let Some((maker, _)) = code.and_then(of) else {
        return model.map(str::to_string);
    };
    let Some(model) = model else {
        return Some(trf!("{maker} 显示器", "{maker} Display"));
    };
    let mut rest = model;
    // `PHL 276E8V` begins with the letters and `DELL U2723QE` with the name.
    for said in [maker, code.unwrap_or_default()] {
        let begins = rest
            .get(..said.len())
            .is_some_and(|b| b.eq_ignore_ascii_case(said));
        let after = rest.get(said.len()..).unwrap_or_default();
        if begins && after.starts_with(' ') {
            rest = after.trim_start();
        }
    }
    Some(format!("{maker} {rest}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_maker_is_said_once() {
        let cases = [
            (Some("AUS"), Some("XG27ACS"), Some("ASUS XG27ACS")),
            (Some("DEL"), Some("DELL U2723QE"), Some("Dell U2723QE")),
            (Some("PHL"), Some("PHL 276E8V"), Some("Philips 276E8V")),
            (Some("GSM"), Some("LG ULTRAGEAR"), Some("LG ULTRAGEAR")),
            (Some("GSM"), Some("LGX"), Some("LG LGX")),
            (Some("XYZ"), Some("Q1"), Some("Q1")),
            (None, Some("Q1"), Some("Q1")),
            (Some("BNQ"), None, Some("BenQ 显示器")),
            (Some("AUS"), Some("屏"), Some("ASUS 屏")),
            (Some("XYZ"), None, None),
        ];
        for (code, model, said) in cases {
            assert_eq!(name(code, model).as_deref(), said, "{code:?} {model:?}");
        }
    }

    #[test]
    fn a_logo_in_letters_takes_the_place_of_the_makers_name() {
        for (logo, name, said) in [
            (4, "ASUS XG27ACS", "XG27ACS"),
            (12, "LG ULTRAGEAR", "ULTRAGEAR"),
            (6, "Dell U2723QE", "Dell U2723QE"),
            (PLAIN, "AOC Q27G3XMN", "AOC Q27G3XMN"),
            (4, "书桌屏", "书桌屏"),
        ] {
            assert_eq!(beside(logo, name), said);
        }
        for logo in WORDS {
            assert!(MAKERS.iter().any(|m| m.2 == Some(logo)), "{logo}");
        }
    }

    #[test]
    fn each_maker_has_its_own_logo_or_the_plain_sign() {
        assert_eq!(logo(Some("BNQ"), None), PLAIN);
        assert_eq!(logo(None, None), PLAIN);
        assert_eq!(logo(Some("DEL"), Some("Dell AW3423DW")), ALIENWARE);
        assert_eq!(logo(Some("DEL"), Some("Dell U2723QE")), 6);
        let numbers = MAKERS.iter().filter_map(|m| m.2);
        assert_eq!(numbers.max(), Some(LOGOS.len() as u32 - 1));
        assert!(MAKERS.is_sorted_by_key(|m| m.0));
        for (dark, light) in LOGOS {
            assert!(dark.starts_with(b"\x89PNG") && light.starts_with(b"\x89PNG"));
            assert_ne!(dark, light);
        }
    }
}
