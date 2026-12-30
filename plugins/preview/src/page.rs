//! The settings' page in FinalTools: what Space does, and the types that are passed over.

use ft_plugin_guest::core::protocol::Level;
use ft_plugin_guest::core::settings::{Group, Kind, Page};

use crate::panel::{self, Look};
use crate::settings::Trouble;

/// The row of an extension that is passed over.
pub fn row(extension: &str) -> String {
    format!("{}.{}", panel::SKIP, panel::row(extension))
}

fn button(label: &str) -> Kind {
    Kind::Button {
        label: label.into(),
        danger: false,
        busy: false,
        confirm: None,
    }
}

pub fn of(look: &Look) -> Page {
    let settings = look.settings;
    let mut page = Page::new();
    if let Some(trouble) = &look.trouble {
        let (says, id, label) = panel::trouble(trouble);
        let title = match trouble {
            Trouble::Unread => "设置文件打不开",
            Trouble::Damaged(_) => "设置已损坏",
        };
        let group = Group::new().row(id, title, button(label)).detail(&says);
        page = page.group(group);
    }
    let mut space = Group::new()
        .toggle(panel::ON, "空白键预览", settings.on)
        .detail("在文件资源管理器或桌面选取文件，按空白键预览，再按一次关闭");
    if settings.on && !look.works {
        space = space
            .row(panel::RETRY, "现在无法使用", button("重试"))
            .detail("Windows 没有把按键告诉这个插件");
    }
    let space = space
        .toggle(panel::HOLD, "按住时预览", settings.hold)
        .detail("按住空白键才显示，放开就关闭")
        .enabled(settings.on)
        .toggle(panel::LEAVE, "离开时关闭", settings.leave)
        .detail("切换到其他窗口时关闭预览，固定的除外")
        .enabled(settings.on)
        .note("以管理员身份运行的窗口里没有作用。要一直能用，请保持「在后台运行」开启。");
    let some = settings.skip.len();
    let value = match some {
        0 => "没有".into(),
        n => format!("{n} 种"),
    };
    let skips = Group::new().link("skips", "略过的类型", "skipped", &value);
    let add = Group::new()
        .text(panel::EXTENSION, "添加扩展名", "", "例如 mp4，按 Enter")
        .note("这些扩展名的文件只显示信息，不读取内容。");
    let all = match some {
        0 => {
            let kind = Kind::Info {
                value: String::new(),
                level: Level::Info,
            };
            Group::new().row("none", "还没有略过的类型", kind)
        }
        _ => settings.skip.iter().fold(Group::new(), |group, name| {
            group.row(&row(name), &format!(".{name}"), button("移除"))
        }),
    };
    page.group(space)
        .group(skips)
        .page("skipped", "略过的类型", vec![add, all])
}
