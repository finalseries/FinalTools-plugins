//! Which edition of a game a file holds, by what every cartridge for the GBA says of itself at its beginning. Two people who have
//! one game each, and not the same one, are told by it what is different.

use lang::{tr, trf, Text};
use serde::{Deserialize, Serialize};

/// Where that is in a game.
const TITLE: usize = 0xa0;
const CODE: usize = 0xac;
const NUMBER: usize = 0xbc;

/// What a cartridge says of itself. It may be anything, also nothing: a game that somebody made at home often leaves it out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Make {
    pub title: [u8; 12],
    /// Three letters for the game and one for where it was sold.
    pub code: [u8; 4],
    /// Which one it is of those that were sold there, from 0 on.
    pub number: u8,
}

/// A game that one of two people plays and the other one does not have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lack {
    pub game: Make,
    /// The same game in another edition, which that one has.
    pub near: Option<Make>,
}

impl Make {
    /// What a game for the GBA says. What is not there is as if it said nothing.
    pub fn of(rom: &[u8]) -> Make {
        let mut make = Make::default();
        if let Some(title) = rom[TITLE.min(rom.len())..].first_chunk() {
            make.title = *title;
        }
        if let Some(code) = rom[CODE.min(rom.len())..].first_chunk() {
            make.code = *code;
        }
        make.number = rom.get(NUMBER).copied().unwrap_or_default();
        make
    }

    /// As it is to be read. It may have come from another computer, so nothing else gets through.
    pub fn title(&self) -> Option<String> {
        let end = self.title.iter().position(|b| *b == 0);
        let title = &self.title[..end.unwrap_or(self.title.len())];
        let plain = title.iter().all(|b| (b' '..=b'~').contains(b));
        let says = title.iter().any(u8::is_ascii_alphanumeric);
        (plain && says).then(|| String::from_utf8_lossy(title).trim().into())
    }

    fn code(&self) -> Option<&str> {
        let says = |b: &u8| b.is_ascii_uppercase() || b.is_ascii_digit();
        // All the same is what is there when nobody filled it in.
        let filled = self.code.iter().any(|b| *b != self.code[0]);
        let code = self.code.iter().all(says) && filled;
        std::str::from_utf8(&self.code).ok().filter(|_| code)
    }

    /// Whether the codes say that it is the same game. None when one of the two has none.
    fn is_by_code(&self, other: &Make) -> Option<bool> {
        Some(self.code()?[..3] == other.code()?[..3])
    }

    /// Whether it is the same game, in whatever edition.
    fn is_like(&self, other: &Make) -> bool {
        // Without a code one of them may have been changed by somebody.
        let by_name = || self.title().is_some_and(|name| other.title() == Some(name));
        self.is_by_code(other).unwrap_or_else(by_name)
    }

    /// The likest of these, if any is the same game. Of two that are as like, the first.
    pub fn nearest(&self, all: &[Make]) -> Option<Make> {
        let far = |m: &&Make| {
            let by_name = self.is_by_code(m).is_none();
            (m.code != self.code, by_name, m.number != self.number)
        };
        all.iter()
            .filter(|m| self.is_like(m))
            .min_by_key(far)
            .copied()
    }

    /// Where it was sold.
    fn place(&self) -> Option<Text> {
        Some(match self.code()?.as_bytes()[3] {
            b'E' => Text::new("美版", "US version"),
            b'P' | b'X' | b'Y' | b'Z' => Text::new("欧版", "European version"),
            b'J' => Text::new("日版", "Japanese version"),
            b'K' => Text::new("韩版", "Korean version"),
            b'C' => Text::new("中国版", "Chinese version"),
            b'D' => Text::new("德国版", "German version"),
            b'F' => Text::new("法国版", "French version"),
            b'S' => Text::new("西班牙版", "Spanish version"),
            b'I' => Text::new("意大利版", "Italian version"),
            b'U' => Text::new("澳大利亚版", "Australian version"),
            _ => return None,
        })
    }

    /// The edition in words. None when it says nothing of it.
    pub fn edition(&self) -> Option<String> {
        let (code, number) = (self.code()?, self.number);
        // Nearly all are the first one.
        let number = match number {
            0 => String::new(),
            _ => format!(" 1.{number}"),
        };
        Some(match self.place() {
            Some(place) => trf!("{place}{number}（{code}）", "{place}{number} ({code})"),
            None => format!("{code}{number}"),
        })
    }
}

/// What a file's content is known by, short enough to be compared by two people. `id`: as [`crate::find::id`] makes it.
pub fn check(id: &str) -> String {
    let id = id.to_uppercase();
    match (id.get(..4), id.get(4..8)) {
        (Some(one), Some(two)) => format!("{one}-{two}"),
        _ => id,
    }
}

impl Lack {
    /// What is different, for whoever `lacks` the game or for the other one. `own` is this person's game, and what it is called here.
    pub fn words(&self, lacks: bool, own: (&Make, &str)) -> String {
        // Who does not lack it plays it.
        let plays = !lacks || own.0.is_like(&self.game);
        let name = match plays {
            true => Some(own.1.to_owned()),
            false => self.says_name(),
        };
        // Nothing is the same game as one that says nothing.
        let Some(name) = name else {
            return tr!("对方玩的那个游戏，你的游戏库里没有一样的文件。两边都要有两个人玩的游戏，而且文件要一样。", "Your library doesn’t have a file that matches your friend’s game. You both need the games you’re both playing, with files that match.").into();
        };
        let Some(near) = &self.near else {
            return self.not_there(lacks, &name);
        };
        if !plays {
            return self.elsewhere(near, &name);
        }
        let (friends, yours) = match lacks {
            true => (&self.game, near),
            false => (near, &self.game),
        };
        match (friends.edition(), yours.edition()) {
            (Some(friends), Some(yours)) if friends != yours => trf!(
                "你们的「{name}」版本不一样：朋友的是{friends}，你的是{yours}。\n两个人换成同一个版本，再联机一次。",
                "You have different versions of “{name}”.\nYour friend’s is the {friends}, and yours is the {yours}.\nUse the same version on both PCs, then connect again."
            ),
            (Some(edition), Some(_)) => trf!(
                "你们的「{name}」都是{edition}，但文件内容不一样：其中一个可能被改过，或者不完整。\n对一下两边的核对码，换成一样的文件，再联机一次。",
                "You both have the {edition} of “{name}”, but the files are different.\nOne may be modified or incomplete. Compare the check codes, use files that match, then connect again."
            ),
            _ => trf!(
                "你们的「{name}」文件内容不一样，可能不是同一个版本。\n对一下两边的核对码，换成一样的文件，再联机一次。",
                "Your files of “{name}” are different. They may not be the same version.\nCompare the check codes, use files that match, then connect again."
            ),
        }
    }

    /// What the two editions call it, or the code when neither has a name.
    fn says_name(&self) -> Option<String> {
        let near = || self.near.as_ref().and_then(Make::title);
        let code = || self.game.code().map(Into::into);
        self.game.title().or_else(near).or_else(code)
    }

    fn named(&self, name: &str) -> String {
        match self.game.edition() {
            Some(edition) => trf!("「{name}」{edition}", "“{name}”, {edition}"),
            None => trf!("「{name}」", "“{name}”"),
        }
    }

    /// For who plays something else, and has the friend's game in the library as `near`. The check code that is on the page is
    /// that of what is played. There may be more in the library than could be read, so it only says what was found.
    fn elsewhere(&self, near: &Make, name: &str) -> String {
        let game = self.named(name);
        match near.edition() {
            Some(yours) if self.game.edition().is_some_and(|e| e != yours) => trf!(
                "朋友玩的是{game}，你的游戏库里没有一样的文件，找到的是{yours}。\n两边都要有两个人玩的游戏，而且是同一个版本。",
                "Your friend is playing {game}.\nYour library doesn’t have a file that matches. It has the {yours}.\nYou both need the games you’re both playing, in the same version."
            ),
            _ => trf!(
                "朋友玩的是{game}，你的游戏库里也有，但文件内容不一样。\n在游戏库里选你的那一个，再点「和朋友联机」，就看得到它的核对码，可以和朋友对一下。",
                "Your friend is playing {game}. You have it too, but the files are different.\nTo compare check codes, choose yours in the library and click Play with a Friend."
            ),
        }
    }

    /// One of the same name may be there and could not be read, so it only says that none is the same.
    fn not_there(&self, lacks: bool, name: &str) -> String {
        let game = self.named(name);
        match lacks {
            true => trf!(
                "朋友玩的是{game}，你的游戏库里没有一样的文件。\n两边都要有两个人玩的游戏，而且文件要一样。",
                "Your friend is playing {game}. Your library doesn’t have a file that matches.\nYou both need the games you’re both playing, with files that match."
            ),
            false => trf!(
                "你玩的是{game}，朋友的游戏库里没有一样的文件。\n两边都要有两个人玩的游戏，而且文件要一样。",
                "You’re playing {game}. Your friend’s library doesn’t have a file that matches.\nYou both need the games you’re both playing, with files that match."
            ),
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn make(title: &str, code: &str, number: u8) -> Make {
        let mut make = Make {
            number,
            ..Make::default()
        };
        make.title[..title.len()].copy_from_slice(title.as_bytes());
        make.code[..code.len()].copy_from_slice(code.as_bytes());
        make
    }

    #[test]
    fn a_game_says_what_it_is() {
        let mut rom = vec![0; 0x200];
        rom[0xa0..0xaa].copy_from_slice(b"HILL STORY");
        rom[0xac..0xb0].copy_from_slice(b"AHSP");
        rom[0xbc] = 2;
        let is = Make::of(&rom);
        assert_eq!(is, make("HILL STORY", "AHSP", 2));
        assert_eq!(is.title().unwrap(), "HILL STORY");
        assert_eq!(is.edition().unwrap(), "欧版 1.2（AHSP）");
        // One that is cut off anywhere says less, and nothing breaks.
        for end in 0..rom.len() {
            let _ = Make::of(&rom[..end]);
        }
        assert_eq!(Make::of(&[]), Make::default());
    }

    #[test]
    fn nothing_but_plain_letters_is_shown() {
        for bad in ["\x1b[31m", "a\nb", "\u{202e}ab", "...", ""] {
            assert_eq!(make(bad, "", 0).title(), None, "{bad:?}");
        }
        for bad in ["", "0000", "ab1E", "A\nBE", "AB"] {
            let is = make("X", bad, 3);
            assert_eq!((is.code(), is.edition()), (None, None), "{bad:?}");
        }
        assert_eq!(make("X", "AHSQ", 1).edition().unwrap(), "AHSQ 1.1");
    }

    #[test]
    fn the_likest_one_is_found() {
        let all = [
            make("OTHER", "AXXE", 0),
            make("HILL", "AHSP", 0),
            make("HILL", "AHSE", 1),
            make("HILL", "AHSE", 0),
            make("HOME", "", 0),
        ];
        let of = |title, code, number| make(title, code, number).nearest(&all);
        assert_eq!(of("HILL", "AHSE", 0), Some(all[3]));
        assert_eq!(of("HILL", "AHSE", 2), Some(all[2]));
        assert_eq!(of("HILL", "AHSJ", 0), Some(all[1]));
        // One that says where it was sold tells more than one that is only called the same.
        let mixed = [make("HILL", "", 0), make("HILL", "AHSP", 1)];
        assert_eq!(make("HILL", "AHSE", 0).nearest(&mixed), Some(mixed[1]));
        // By its name when one of the two says no more, and never because both say nothing.
        assert_eq!(of("HOME", "AHOE", 0), Some(all[4]));
        assert_eq!(of("HILL", "AZZE", 0), None);
        assert_eq!(of("", "", 0), None);
        assert_eq!(make("", "", 0).nearest(&[make("", "", 0)]), None);
    }

    #[test]
    fn both_are_told_what_is_different() {
        let (us, eu) = (make("HILL", "AHSE", 0), make("HILL", "AHSP", 0));
        let lack = Lack {
            game: us,
            near: Some(eu),
        };
        // The one who lacks it has the European one, and the other one plays the American.
        let words = lack.words(true, (&eu, "山丘"));
        assert!(words.contains("「山丘」版本不一样：朋友的是美版（AHSE），你的是欧版（AHSP）"));
        let words = lack.words(false, (&us, "山丘"));
        assert!(words.contains("朋友的是欧版（AHSP），你的是美版（AHSE）"));
        // The person plays something else, so it has the name that it gives itself.
        // And what is in the library is not what the check code on the page is of.
        let other = (&make("OTHER", "AXXE", 0), "别的");
        let words = lack.words(true, other);
        let says =
            "朋友玩的是「HILL」美版（AHSE），你的游戏库里没有一样的文件，找到的是欧版（AHSP）";
        assert!(words.contains(says) && !words.contains("核对码"), "{words}");

        // There may be more of them than the one that is named.
        let all = [eu, make("HILL", "AHSJ", 0)];
        let near = us.nearest(&all);
        let words = Lack { game: us, near }.words(true, other);
        assert!(words.contains(says) && !words.contains("只有"), "{words}");

        let changed = Lack {
            game: us,
            near: Some(us),
        };
        let words = changed.words(true, (&us, "山丘"));
        assert!(words.contains("都是美版（AHSE），但文件内容不一样"));
        let words = changed.words(true, other);
        assert!(
            words.contains("你的游戏库里也有，但文件内容不一样"),
            "{words}"
        );
        let home = make("HOME", "", 0);
        let of_home = Lack {
            game: home,
            near: Some(home),
        };
        assert!(of_home
            .words(true, (&home, "家"))
            .contains("「家」文件内容不一样"));

        let none = Lack {
            game: us,
            near: None,
        };
        assert!(none
            .words(true, other)
            .contains("朋友玩的是「HILL」美版（AHSE），你的游戏库里没有一样的文件"));
        assert!(none
            .words(false, (&us, "山丘"))
            .contains("你玩的是「山丘」美版（AHSE），朋友的游戏库里没有一样的文件"));
        let nothing = Lack {
            game: Make::default(),
            near: None,
        };
        assert!(nothing.words(true, other).contains("对方玩的那个游戏"));
    }

    #[test]
    fn a_game_without_a_name_is_named_all_the_same() {
        let (us, japan) = (make("", "AHSE", 0), make("", "AHSJ", 0));
        let other = (&make("OTHER", "AXXE", 0), "别的");
        let of = |game, near| Lack { game, near };
        let words = of(us, Some(japan)).words(true, other);
        assert!(words.contains("朋友玩的是「AHSE」美版（AHSE）"), "{words}");
        let words = of(us, Some(make("HILL", "AHSJ", 0))).words(true, other);
        assert!(words.contains("朋友玩的是「HILL」美版（AHSE）"), "{words}");
        let words = of(us, None).words(true, other);
        assert!(words.contains("「AHSE」美版（AHSE）"), "{words}");
        // The person's own game is called as it is here, also when it says nothing.
        let nothing = Make::default();
        let words = of(nothing, None).words(false, (&nothing, "家"));
        assert!(
            words.contains("你玩的是「家」，朋友的游戏库里没有"),
            "{words}"
        );
    }

    #[test]
    fn it_is_all_in_english_too() {
        lang::with(lang::Lang::En, || {
            let all = [
                make("HILL", "AHSE", 1),
                make("HILL", "AHSP", 0),
                make("HILL", "AHSQ", 0),
                make("HILL", "", 0),
                Make::default(),
            ];
            for game in all {
                for near in all.map(Some).into_iter().chain([None]) {
                    for lacks in [true, false] {
                        let words = Lack { game, near }.words(lacks, (&all[0], "Hill"));
                        assert!(
                            !lang::has_chinese(&words) && !words.contains("“”"),
                            "{words}"
                        );
                    }
                }
            }
        });
    }

    #[test]
    fn a_check_code_is_short() {
        assert_eq!(check("3f2a9c1b00000000"), "3F2A-9C1B");
        assert_eq!(check("3f"), "3F");
    }
}
