//! The settings' page in FinalTools: the ring as it is, the keys and where they are left alone, where each thing is, and files.

use ft_plugin_guest::core::settings::{Group, Look, Page, Place, Preview};
use lang::{tr, trf};

use crate::keys;
use crate::store::{Program, Settings, WAYS};

pub const LAUNCH: &str = "launch";
/// Which keys those are: [`TWICE`] or [`TOGETHER`].
pub const PRESS: &str = "press";
pub const TWICE: &str = "twice";
pub const TOGETHER: &str = "together";
pub const KEYS: &str = "keys";
pub const FULL: &str = "full";
pub const FILES: &str = "files";
/// Before the number of a program.
pub const NOT_IN: &str = "not";
/// Before the number of what is on the ring.
pub const NAME: &str = "name";
pub const WAY: &str = "way";
pub const REMOVE: &str = "remove";

/// `ring` is a picture of it. `has_files`: another plug-in does something with files. `programs` are those there is something to
/// say about, each with its number.
pub fn of(
    settings: &Settings,
    ring: Option<&[u8]>,
    has_files: bool,
    programs: &[(usize, &Program)],
) -> Page {
    let mut page = Page::new();
    let mut open = Group::titled(tr!("启动应用", "Open apps"));
    if let Some(ring) = ring {
        let index = page.picture(ring);
        open = open.preview(Preview {
            place: Place::Plain,
            look: Look::Picture { index, dark: None },
        });
    }
    let is_twice = settings.keys == keys::TWICE;
    let has_none = settings.keys.is_empty();
    let how = match has_none {
        true => tr!(
            "还没有快捷键。有了以后，按住它，往应用的方向甩一下鼠标，松开就打开",
            "There’s no shortcut yet. Once there is, hold it, flick the mouse toward an app, and release to open it."
        ).to_owned(),
        false => trf!(
            "{}，往应用的方向甩一下鼠标，松开就打开",
            "{}, flick the mouse toward an app, and release to open it.",
            keys::how(&settings.keys)
        ),
    };
    let presses = [
        (TWICE, tr!("连按两下 Ctrl", "Ctrl twice")),
        (TOGETHER, tr!("快捷键", "Shortcut")),
    ];
    let press = if is_twice { TWICE } else { TOGETHER };
    // Keys another program has can be changed while there is no ring for them.
    let mut open = open
        .toggle(
            LAUNCH,
            tr!("启动圆环", "Use the ring to open apps"),
            settings.launch,
        )
        .detail(&how)
        .segments(
            PRESS,
            tr!("怎么打开", "Open the ring with"),
            &presses,
            press,
        );
    if !is_twice {
        open = open.hotkey(
            KEYS,
            tr!("按住这个键", "Hold this shortcut"),
            &settings.keys,
        );
        if has_none {
            open = open.detail(match settings.launch {
                true => tr!(
                    "常用的几个都被别的程序占用了，录一个别的",
                    "Other apps are using the suggested ones. Record a different one."
                ),
                false => tr!(
                    "打开「启动圆环」时自动选一个没被占用的，也可以自己录",
                    "When you turn on “Use the ring to open apps”, a free one is chosen for you. You can also record your own."
                ),
            });
        }
    }
    let count = match settings.not_in.len() {
        0 => tr!("没有", "None").to_owned(),
        count => trf!(zh: ("{count} 个"), en: ("{}", lang::count(count, "app", "apps"))),
    };
    let open = open
        .toggle(
            FULL,
            tr!("全屏时也能用", "Available in full screen"),
            settings.full,
        )
        .enabled(settings.launch)
        .detail(tr!(
            "平常在全屏的游戏和影片里，按键留给它们用",
            "When this is off, full-screen games and videos keep the keys to themselves."
        ))
        .link(
            "apart",
            tr!("不启动圆环的程序", "Apps Without the Ring"),
            "programs",
            &count,
        )
        .detail(tr!(
            "例如用窗口模式玩的游戏",
            "Such as games you play in a window."
        ));
    let mut apart = Group::titled(tr!(
        "用这些程序时，按键留给它们",
        "These apps keep the keys to themselves"
    ));
    for (number, program) in programs {
        let is_in = settings.not_in.iter().any(|p| p.file == program.file);
        apart = apart
            .toggle(&format!("{NOT_IN}{number}"), &program.name, is_in)
            .detail(&program.file);
    }
    let apart = apart.note(
        tr!(
            "这里是现在开着的程序。没看到要找的，先打开它，再重新打开这一页。\
            按住 Ctrl 拖文件的圆环不受影响。",
            "These are the apps that are open now. If you don’t see the one you want, open it, and then reopen this page. \
            The ring for files you drag with Ctrl held isn’t affected."
        ),
    );
    let mut on_it = Group::titled(tr!("圆环上的", "On the ring"));
    let mut pages = Vec::new();
    for ((_, way), item) in WAYS.iter().zip(&settings.items) {
        let Some(item) = item else { continue };
        let (number, id) = (item.number, format!("item{}", item.number));
        on_it = on_it.link(
            &format!("to{number}"),
            &item.name,
            &id,
            &trf!("往{way}", "{way}"),
        );
        let ways: Vec<_> = WAYS
            .iter()
            .enumerate()
            .map(|(n, (_, way))| (n, way.s()))
            .collect();
        let place = settings.place(number).unwrap_or_default();
        let group = Group::new()
            .text(
                &format!("{NAME}{number}"),
                tr!("名字", "Name"),
                &item.name,
                "",
            )
            .choice(
                &format!("{WAY}{number}"),
                tr!("方向", "Position"),
                &ways,
                place,
            )
            .detail(tr!(
                "那边已经有一个时，两个互换",
                "If something is already there, the two switch places."
            ))
            .danger(
                &format!("{REMOVE}{number}"),
                tr!("从圆环上移除…", "Remove from Ring…"),
                tr!(
                    "只是不再放在圆环上，应用本身不会被删除。",
                    "It’s only taken off the ring. The app itself isn’t deleted."
                ),
                tr!("移除", "Remove"),
            );
        pages.push((id, item.name.clone(), group));
    }
    let on_it = on_it
        .panel("add", tr!("添加应用…", "Add Apps…"), "")
        .note(tr!(
            "最多 8 个。应用、游戏、文件夹和文件都可以，在面板里打名字，或把图标拖进去。",
            "Up to 8 apps, games, folders, or files. Type a name in the panel, or drag an icon into it."
        ));
    let files = Group::titled(tr!("拖文件", "Drag files"))
        .toggle(FILES, tr!(
            "按住 Ctrl 拖文件时显示圆环",
            "Show the ring when you drag files with Ctrl held"
        ), settings.files)
        .detail(tr!(
            "在圆环上选要转成的格式，由「格式转换」来转",
            "Choose a format on the ring, and File Converter converts the files."
        ))
        .info("convert", tr!("格式转换", "File Converter"), if has_files { tr!(
            "已接上",
            "Connected"
        ) } else { tr!("没有接上", "Not connected") })
        .note(match has_files {
            true => tr!(
                "要先按住 Ctrl 再拖；拖到一半才按，还是原来的复制。以管理员身份运行的窗口里没有作用。",
                "Hold Ctrl before you start to drag. If you press it partway, the files are copied as usual. This doesn’t work in windows that run as administrator."
            ),
            false => tr!(
                "要在扩展商店里安装「格式转换」，或更新到最新版本，并让它在后台运行。",
                "Install File Converter from the Extension Store, or update it to the latest version, and let it run in the background."
            ),
        });
    page = page.group(open).group(on_it).group(files);
    page = page.page(
        "programs",
        tr!("不启动圆环的程序", "Apps Without the Ring"),
        vec![apart],
    );
    for (id, name, group) in pages {
        page = page.page(&id, &name, vec![group]);
    }
    page
}
