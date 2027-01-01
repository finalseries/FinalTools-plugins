//! The settings' page in FinalTools: what Space does, and the types that are passed over.

use ft_plugin_guest::core::protocol::Level;
use ft_plugin_guest::core::settings::{Group, Kind, Page};
use lang::{tr, trf};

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
            Trouble::Unread => tr!("设置文件打不开", "Couldn’t open the settings file"),
            Trouble::Damaged(_) => tr!("设置已损坏", "The settings are damaged"),
        };
        let group = Group::new().row(id, title, button(label)).detail(&says);
        page = page.group(group);
    }
    let mut space = Group::new()
        .toggle(panel::ON, tr!("空白键预览", "Preview with Space"), settings.on)
        .detail(tr!("在文件资源管理器或桌面选取文件，按空白键预览，再按一次关闭", "Select a file in File Explorer or on the desktop and press Space to preview it. Press it again to close."));
    if settings.on && !look.works {
        space = space
            .row(
                panel::RETRY,
                tr!("现在无法使用", "Not working right now"),
                button(tr!("重试", "Try Again")),
            )
            .detail(tr!(
                "Windows 没有把按键告诉这个插件",
                "Windows isn’t passing key presses to this extension."
            ));
    }
    let space = space
        .toggle(panel::HOLD, tr!("按住时预览", "Preview while holding"), settings.hold)
        .detail(tr!("按住空白键才显示，放开就关闭", "Shows the preview only while you hold Space."))
        .enabled(settings.on)
        .toggle(panel::LEAVE, tr!("离开时关闭", "Close when switching away"), settings.leave)
        .detail(tr!("切换到其他窗口时关闭预览，固定的除外", "Closes the preview when you switch to another window, unless it’s pinned."))
        .enabled(settings.on)
        .note(tr!("以管理员身份运行的窗口里没有作用。要一直能用，请保持「在后台运行」开启。", "This doesn’t work in windows run as administrator. To keep it available, leave “Run in background” on."));
    let some = settings.skip.len();
    let value = match some {
        0 => tr!("没有", "None").into(),
        n => trf!(zh: ("{n} 种"), en: ("{}", lang::count(n, "type", "types"))),
    };
    let skips = Group::new().link(
        "skips",
        tr!("略过的类型", "Skipped types"),
        "skipped",
        &value,
    );
    let add = Group::new()
        .text(
            panel::EXTENSION,
            tr!("添加扩展名", "Add a file extension"),
            "",
            tr!("例如 mp4，按 Enter", "For example, mp4. Press Enter"),
        )
        .note(panel::SKIPS.s());
    let all = match some {
        0 => {
            let kind = Kind::Info {
                value: String::new(),
                level: Level::Info,
            };
            Group::new().row("none", tr!("还没有略过的类型", "No skipped types"), kind)
        }
        _ => settings.skip.iter().fold(Group::new(), |group, name| {
            group.row(
                &row(name),
                &format!(".{name}"),
                button(tr!("移除", "Remove")),
            )
        }),
    };
    page.group(space).group(skips).page(
        "skipped",
        tr!("略过的类型", "Skipped Types"),
        vec![add, all],
    )
}
