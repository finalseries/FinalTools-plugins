//! What is meant by what was typed on the card, and what comes of it, in words.

use convert_core::{even, within, To, FILM_SIDE};

/// On a side: more a JPEG cannot have.
const SIDE: u32 = 65_500;
/// More dots than these are not made.
const DOTS: u64 = 400_000_000;
/// In hundredths.
const PERCENT: u32 = 400;
/// In megabytes.
const MOST: f64 = 1000.;

/// As it was typed.
pub enum Typed<'a> {
    Percent(&'a str),
    /// The width and the height.
    Sides(&'a str, &'a str),
    /// In megabytes.
    Most(&'a str),
}

/// What is known of the files.
#[derive(Clone, Debug, Default)]
pub struct About {
    pub count: usize,
    /// They are films and not pictures.
    pub is_film: bool,
    /// Of the one, once it was read.
    pub size: Option<(u32, u32)>,
    /// Nothing here can read it yet.
    pub is_unknown: bool,
    /// Why it could not be.
    pub unread: Option<String>,
    /// How many bytes the largest has.
    pub largest: u64,
}

impl About {
    /// Whether its sides are still to come.
    pub fn is_read_first(&self) -> bool {
        let is_known = self.size.is_some() || self.unread.is_some() || self.is_unknown;
        self.count == 1 && !is_known
    }
}

impl About {
    /// Before what is said of every one, if there are several.
    pub fn each(&self) -> &'static str {
        match (self.count > 1, self.is_film) {
            (false, _) => "",
            (_, true) => "每个都",
            _ => "每张都",
        }
    }

    /// As it can be made.
    fn made(&self, size: (u32, u32)) -> (u32, u32) {
        match self.is_film {
            true => even(size),
            false => size,
        }
    }
}

/// What is to be done, and what comes of it: words, and after them what matters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Will {
    pub to: To,
    pub says: String,
    pub size: String,
}

/// A number, as a hand on any keyboard has it.
fn number(text: &str) -> Option<f64> {
    let plain = |c: char| match c {
        '０'..='９' => char::from(b'0' + (u32::from(c) - u32::from('０')) as u8),
        '．' | '。' | ',' | '，' => '.',
        _ => c,
    };
    let text: String = text.trim().chars().map(plain).collect();
    // `parse` takes "inf" and "1e9" too.
    let is_number = text.chars().all(|c| c.is_ascii_digit() || c == '.');
    text.parse().ok().filter(|_| is_number)
}

/// A whole one that is at least one.
pub fn whole(text: &str) -> Option<u32> {
    let number = number(text)?.round();
    (1. ..=f64::from(u32::MAX))
        .contains(&number)
        .then_some(number as u32)
}

pub fn sides((wide, high): (u32, u32)) -> String {
    format!("{wide} × {high}")
}

/// The other side of the picture when one was typed: it keeps its shape.
pub fn beside(side: u32, to: u32, of: u32) -> u32 {
    convert_core::beside(side, to, of)
}

/// Why not is said in words too. An empty reason is none that has to be said.
pub fn will(typed: &Typed, about: &About) -> Result<Will, String> {
    let fits = |size: (u32, u32)| {
        let dots = u64::from(size.0) * u64::from(size.1);
        let side = if about.is_film { FILM_SIDE } else { SIDE };
        match size.0.max(size.1) <= side && dots <= DOTS {
            true => Ok(()),
            false => Err("太大了，做不出来".to_owned()),
        }
    };
    match *typed {
        Typed::Percent(text) => {
            let Some(percent) = whole(text).filter(|n| *n <= PERCENT) else {
                return Err(format!("填 1 到 {PERCENT} 之间的数字"));
            };
            if percent == 100 {
                return Err("100% 和原来一样大".into());
            }
            let to = To::Scaled(percent as u16);
            let Some(size) = about.size else {
                let each = about.each();
                return Ok(Will {
                    to,
                    says: format!("{each}变成原来的"),
                    size: format!("{percent}%"),
                });
            };
            // As it is made.
            let part = |side: u32| beside(side, percent, 100);
            let size = about.made((part(size.0), part(size.1)));
            fits(size)?;
            Ok(Will {
                to,
                says: "变成".into(),
                size: sides(size),
            })
        }
        Typed::Sides(wide, high) => {
            let (Some(wide), Some(high)) = (whole(wide), whole(high)) else {
                return Err("填宽和高，单位是像素".into());
            };
            if about.is_film && wide.min(high) < 2 {
                return Err("视频每边至少 2 像素".into());
            }
            if let Some(why) = &about.unread {
                return Err(why.clone());
            }
            // One that is not read yet may have to be made larger.
            if about.is_read_first() {
                let what = if about.is_film { "视频" } else { "图片" };
                return Err(format!("正在读取{what}…"));
            }
            let Some(size) = about.size else {
                fits((wide, high))?;
                return Ok(Will {
                    to: To::Sized(wide, high, false),
                    says: format!("{}不超过", about.each()),
                    size: sides((wide, high)),
                });
            };
            let made = within(size, (wide, high));
            fits(made)?;
            if about.made(made) == size {
                return Err("和原来一样大".into());
            }
            Ok(Will {
                to: To::Sized(made.0, made.1, true),
                says: "变成".into(),
                size: sides(about.made(made)),
            })
        }
        Typed::Most(text) => {
            // Never more than was written.
            let most = number(text).filter(|n| *n <= MOST);
            let most = most.map(|n| (n * 1024.).floor() as u32);
            let Some(most) = most.filter(|n| *n > 0) else {
                return Err(format!("填 0.01 到 {MOST:.0} 之间的数字"));
            };
            if about.largest > 0 && about.largest <= u64::from(most) << 10 {
                let all = if about.count > 1 { "都" } else { "" };
                return Err(format!("{all}已经不超过这么大了"));
            }
            Ok(Will {
                to: To::Smaller(Some(most)),
                says: "先降低质量，不够再缩小尺寸".into(),
                size: String::new(),
            })
        }
    }
}

/// How large a file is, for a person.
pub fn bytes(bytes: u64) -> String {
    const MEGA: f64 = (1 << 20) as f64;
    match bytes as f64 / MEGA {
        n if n >= 9.95 => format!("{n:.0} MB"),
        n if n >= 0.1 => format!("{n:.1} MB"),
        n => format!("{:.0} KB", (n * 1024.).max(1.)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one() -> About {
        About {
            count: 1,
            size: Some((4032, 3024)),
            unread: None,
            largest: 8 << 20,
            ..About::default()
        }
    }

    #[test]
    fn a_film_has_even_sides_and_may_not_be_read() {
        let mut film = About {
            is_film: true,
            size: Some((1919, 1079)),
            ..one()
        };
        let made = will(&Typed::Percent("50"), &film).unwrap();
        assert_eq!(made.size, "960 × 540");
        let made = will(&Typed::Sides("1001", "9999"), &film).unwrap();
        let to = To::Sized(1001, 563, true);
        assert_eq!((made.to, &*made.size), (to, "1000 × 562"));
        assert!(will(&Typed::Percent("400"), &film).is_ok());
        assert!(will(&Typed::Sides("9000", "9000"), &film).is_err());
        let odd = will(&Typed::Sides("1918", "1078"), &film).unwrap();
        assert_eq!(odd.size, "1918 × 1078");
        film.size = Some((1920, 1080));
        assert!(will(&Typed::Sides("1920", "1080"), &film).is_err());
        assert!(will(&Typed::Sides("1", "1"), &film).is_err());
        (film.size, film.is_unknown) = (None, true);
        assert!(will(&Typed::Sides("1", "720"), &film).is_err());
        let made = will(&Typed::Sides("1280", "720"), &film).unwrap();
        assert_eq!(made.to, To::Sized(1280, 720, false));
        assert_eq!(made.says + &made.size, "不超过1280 × 720");
    }

    #[test]
    fn a_number_says_what_comes_of_it() {
        let says = |typed: Typed| will(&typed, &one()).map(|w| (w.to, w.size));
        for text in ["60", " 60 ", "６０", "60.2"] {
            let made = says(Typed::Percent(text)).unwrap();
            assert_eq!(made, (To::Scaled(60), "2419 × 1814".into()), "{text}");
        }
        for text in ["", "0", "401", "1e2", "inf", "-5", "六十", "100"] {
            assert!(says(Typed::Percent(text)).is_err(), "{text}");
        }
        let sides = |wide, high| says(Typed::Sides(wide, high));
        let made = (To::Sized(1920, 1440, true), "1920 × 1440".into());
        assert_eq!(sides("1920", "1440"), Ok(made.clone()));
        assert_eq!(sides("1920", "9999"), Ok(made), "it keeps its shape");
        for (wide, high) in [("4032", "3024"), ("1920", ""), ("65000", "65000")] {
            assert!(sides(wide, high).is_err(), "{wide} × {high}");
        }
    }

    #[test]
    fn what_is_small_enough_already_is_not_made_smaller() {
        let to = |text| will(&Typed::Most(text), &one()).map(|w| w.to);
        assert_eq!(to("2"), Ok(To::Smaller(Some(2048))));
        assert_eq!(to("1。5"), Ok(To::Smaller(Some(1536))));
        assert_eq!(to("0.2"), Ok(To::Smaller(Some(204))), "not more");
        assert_eq!(to("0.01"), Ok(To::Smaller(Some(10))));
        for text in ["8", "9", "0", "0.0001", "1001", ""] {
            assert!(to(text).is_err(), "{text}");
        }
    }

    #[test]
    fn of_several_no_size_is_said_that_they_do_not_have() {
        let all = About {
            count: 3,
            ..About::default()
        };
        let made = will(&Typed::Percent("60"), &all).unwrap();
        assert_eq!(made.says + &made.size, "每张都变成原来的60%");
        let made = will(&Typed::Sides("1920", "1080"), &all).unwrap();
        assert_eq!(made.to, To::Sized(1920, 1080, false));
    }

    #[test]
    fn a_size_is_short() {
        let mega = |n: f64| bytes((n * 1_048_576.) as u64);
        assert_eq!(mega(8.44), "8.4 MB");
        assert_eq!(mega(24.), "24 MB");
        assert_eq!((bytes(3000), bytes(3)), ("3 KB".into(), "1 KB".into()));
    }
}
