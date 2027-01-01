//! The settings' page in FinalTools: which Home Assistant this computer is signed in to, and the way out. Who is signed in to
//! none does so in the panel, where the houses around are looked for.

use ft_plugin_guest::core::protocol::Level;
use ft_plugin_guest::core::settings::{Group, Kind, Page};
use lang::{tr, Text};

use crate::kept::Folder;

/// The only row that does something here.
pub const SIGN_OUT: &str = "sign-out";
/// What goes with it, asked before.
pub const GOES: Text = Text::new(
    "会删掉这台电脑上的登录信息，收藏会留着",
    "Removes your sign-in from this PC. Your favorites stay",
);
/// It is out here, and the other side does not know.
pub const UNTOLD: Text = Text::new(
    "这台电脑已退出。没能告诉 Home Assistant，可以在它的「个人资料 › 安全」里删掉这次登录",
    "You’re signed out on this PC, but Home Assistant couldn’t be told. You can remove this sign-in there, in your profile under Security",
);

/// `untold`: see [`UNTOLD`].
pub fn page(folder: &Folder, untold: bool) -> Page {
    let Some(account) = folder.account() else {
        let sign_in = Group::new()
            .panel("sign-in", tr!("登录 Home Assistant", "Sign In to Home Assistant"), "")
            .detail(tr!("在浏览器里登录你自己的那一台，密码不经过插件", "Sign in to your own Home Assistant in the browser. The extension never sees your password"));
        let note = if untold { UNTOLD.s() } else { "" };
        return Page::new().group(sign_in.note(note));
    };
    let kind = Kind::Info {
        // A name may be longer than a row takes.
        value: account.address.to_string().chars().take(80).collect(),
        level: Level::Info,
    };
    let own = Group::new()
        .row("house", tr!("已登录", "Signed in to"), kind)
        .danger(
            SIGN_OUT,
            tr!("退出登录…", "Sign Out…"),
            GOES.s(),
            tr!("退出登录", "Sign Out"),
        );
    Page::new().group(own)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::address::Address;
    use crate::kept::tests::Temporary;
    use crate::kept::{Account, Key};

    #[test]
    fn it_is_in_english_too() {
        lang::with(lang::Lang::En, || {
            let folder = Temporary::new();
            let out = page(&folder.0, true);
            folder.0.keep_account(&Account {
                address: Address::read("192.168.1.5").unwrap(),
                key: Key::Made("x".into()),
            });
            for page in [out, page(&folder.0, false)] {
                assert_eq!(page.check(0), Ok(()));
                let all = format!("{page:?}");
                assert!(!lang::has_chinese(&all), "{all}");
            }
        });
    }

    #[test]
    fn it_says_where_one_is_signed_in_and_never_with_what() {
        let folder = Temporary::new();
        let out = page(&folder.0, false);
        assert_eq!(out.check(0), Ok(()));
        assert!(out.row("sign-in").is_some() && out.row(SIGN_OUT).is_none());
        assert_eq!(page(&folder.0, true).groups[0].note, UNTOLD);
        assert_eq!(page(&folder.0, true).check(0), Ok(()));
        let host = format!("{}.example.org", vec!["long"; 40].join("."));
        folder.0.keep_account(&Account {
            address: Address::read(&host).unwrap(),
            key: Key::Made("the-secret".into()),
        });
        let within = page(&folder.0, false);
        assert_eq!(within.check(0), Ok(()));
        assert!(within.row(SIGN_OUT).is_some());
        assert!(!format!("{within:?}").contains("the-secret"));
    }
}
