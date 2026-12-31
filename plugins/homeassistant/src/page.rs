//! The settings' page in FinalTools: which Home Assistant this computer is signed in to, and the way out. Who is signed in to
//! none does so in the panel, where the houses around are looked for.

use ft_plugin_guest::core::protocol::Level;
use ft_plugin_guest::core::settings::{Group, Kind, Page};

use crate::kept::Folder;

/// The only row that does something here.
pub const SIGN_OUT: &str = "sign-out";
/// What goes with it, asked before.
pub const GOES: &str = "会删掉这台电脑上的登录信息，收藏会留着";
/// It is out here, and the other side does not know.
pub const UNTOLD: &str =
    "这台电脑已退出。没能告诉 Home Assistant，可以在它的「个人资料 › 安全」里删掉这次登录";

/// `untold`: see [`UNTOLD`].
pub fn page(folder: &Folder, untold: bool) -> Page {
    let Some(account) = folder.account() else {
        let sign_in = Group::new()
            .panel("sign-in", "登录 Home Assistant", "")
            .detail("在浏览器里登录你自己的那一台，密码不经过插件");
        let note = if untold { UNTOLD } else { "" };
        return Page::new().group(sign_in.note(note));
    };
    let kind = Kind::Info {
        // A name may be longer than a row takes.
        value: account.address.to_string().chars().take(80).collect(),
        level: Level::Info,
    };
    let own =
        Group::new()
            .row("house", "已登录", kind)
            .danger(SIGN_OUT, "退出登录…", GOES, "退出登录");
    Page::new().group(own)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::address::Address;
    use crate::kept::tests::Temporary;
    use crate::kept::{Account, Key};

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
