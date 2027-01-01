//! The settings' page in FinalTools: the ring as it is, the keys and where they are left alone, where each thing is, and files.

use ft_plugin_guest::core::settings::{Group, Look, Page, Place, Preview};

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
    let mut open = Group::titled("启动应用");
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
        true => "还没有快捷键。有了以后，按住它，往应用的方向甩一下鼠标，松开就打开".to_owned(),
        false => format!(
            "{}，往应用的方向甩一下鼠标，松开就打开",
            keys::how(&settings.keys)
        ),
    };
    let presses = [(TWICE, "连按两下 Ctrl"), (TOGETHER, "快捷键")];
    let press = if is_twice { TWICE } else { TOGETHER };
    // Keys another program has can be changed while there is no ring for them.
    let mut open = open
        .toggle(LAUNCH, "启动圆环", settings.launch)
        .detail(&how)
        .segments(PRESS, "怎么打开", &presses, press);
    if !is_twice {
        open = open.hotkey(KEYS, "按住这个键", &settings.keys);
        if has_none {
            open = open.detail(match settings.launch {
                true => "常用的几个都被别的程序占用了，录一个别的",
                false => "打开「启动圆环」时自动选一个没被占用的，也可以自己录",
            });
        }
    }
    let count = match settings.not_in.len() {
        0 => "没有".to_owned(),
        count => format!("{count} 个"),
    };
    let open = open
        .toggle(FULL, "全屏时也能用", settings.full)
        .enabled(settings.launch)
        .detail("平常在全屏的游戏和影片里，按键留给它们用")
        .link("apart", "不启动圆环的程序", "programs", &count)
        .detail("例如用窗口模式玩的游戏");
    let mut apart = Group::titled("用这些程序时，按键留给它们");
    for (number, program) in programs {
        let is_in = settings.not_in.iter().any(|p| p.file == program.file);
        apart = apart
            .toggle(&format!("{NOT_IN}{number}"), &program.name, is_in)
            .detail(&program.file);
    }
    let apart = apart.note(
        "这里是现在开着的程序。没看到要找的，先打开它，再重新打开这一页。\
        按住 Ctrl 拖文件的圆环不受影响。",
    );
    let mut on_it = Group::titled("圆环上的");
    let mut pages = Vec::new();
    for ((_, way), item) in WAYS.iter().zip(&settings.items) {
        let Some(item) = item else { continue };
        let (number, id) = (item.number, format!("item{}", item.number));
        on_it = on_it.link(&format!("to{number}"), &item.name, &id, &format!("往{way}"));
        let ways: Vec<_> = WAYS
            .iter()
            .enumerate()
            .map(|(n, (_, way))| (n, *way))
            .collect();
        let place = settings.place(number).unwrap_or_default();
        let group = Group::new()
            .text(&format!("{NAME}{number}"), "名字", &item.name, "")
            .choice(&format!("{WAY}{number}"), "方向", &ways, place)
            .detail("那边已经有一个时，两个互换")
            .danger(
                &format!("{REMOVE}{number}"),
                "从圆环上移除…",
                "只是不再放在圆环上，应用本身不会被删除。",
                "移除",
            );
        pages.push((id, item.name.clone(), group));
    }
    let on_it = on_it
        .panel("add", "添加应用…", "")
        .note("最多 8 个。应用、游戏、文件夹和文件都可以，在面板里打名字，或把图标拖进去。");
    let files = Group::titled("拖文件")
        .toggle(FILES, "按住 Ctrl 拖文件时显示圆环", settings.files)
        .detail("在圆环上选要转成的格式，由「格式转换」来转")
        .info("convert", "格式转换", if has_files { "已接上" } else { "没有接上" })
        .note(match has_files {
            true => "要先按住 Ctrl 再拖；拖到一半才按，还是原来的复制。以管理员身份运行的窗口里没有作用。",
            false => "要在扩展商店里安装「格式转换」，或更新到最新版本，并让它在后台运行。",
        });
    page = page.group(open).group(on_it).group(files);
    page = page.page("programs", "不启动圆环的程序", vec![apart]);
    for (id, name, group) in pages {
        page = page.page(&id, &name, vec![group]);
    }
    page
}
