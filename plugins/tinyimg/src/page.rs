//! The plug-in's page in FinalTools: where the results go, and whether Tinify makes them. How hard to press is not here: it is
//! chosen with the pictures there, and those are done again with it.

use ft_plugin_guest::core::settings::{Group, Page, Value};
use lang::{tr, trf, Text};

use crate::state::State;
use crate::tinify::key_ok;

pub const BESIDE: Text = Text::new(
    "另存为 <名>.min，原图不动",
    "Saved as <name>.min. The original isn’t changed.",
);
pub const REPLACE: Text = Text::new(
    "原图移到回收站，可以从那里还原",
    "The original moves to the Recycle Bin, where you can restore it.",
);

/// Why nothing can be changed.
const UNREAD: Text = Text::new(
    "FinalTools 读不到之前的设置，现在改了也留不住。请重新打开 FinalTools 再试",
    "FinalTools couldn’t read your settings, so changes can’t be saved. Quit and reopen FinalTools, then try again."
);

pub fn page(state: &State) -> Page {
    let s = &state.settings;
    // By the ids that the panel's buttons have as well.
    let places = [
        ("beside", tr!("原图旁边", "Next to original")),
        ("replace", tr!("替换原图", "Replace original")),
    ];
    let (place, meaning) = match s.replace {
        true => ("replace", REPLACE),
        false => ("beside", BESIDE),
    };
    let saves = Group::new()
        .segments(
            "place",
            tr!("压好的图片存到", "Save compressed images"),
            &places,
            place,
        )
        .detail(&meaning);
    let has_key = key_ok(&s.key);
    let cloud = match (s.cloud, has_key) {
        (true, true) => tr!(
            "图片会上传，在它的服务器上最多保留 48 小时；画质由它决定",
            "Images are uploaded and kept on its servers for up to 48 hours. Tinify decides the quality."
        ),
        (true, false) => tr!(
            "还没有密钥，图片先在本机压缩，不会上传",
            "There’s no key yet, so images are compressed on this PC and not uploaded."
        ),
        (false, _) => tr!("关着时图片不会离开这台电脑", "While this is off, images never leave this PC."),
    };
    let count = state.cloud_count.as_ref().filter(|c| c.key == s.key);
    let count = count.map(|c| trf!(zh: ("本月已用 {} 次", c.times), en: ("{} this month", lang::count(c.times, "compression", "compressions"))));
    let note = tr!(
        "密钥在 tinify.com 申请，每月 500 次免费，加密保存在这台电脑上。写了大小或边长限制的图片仍在本机压缩。\
        条款：tinypng.com/terms",
        "Get a key at tinify.com. 500 compressions a month are free. The key is stored encrypted on this PC, and is sent to \
        Tinify to sign in when images are compressed there. Images with a size or dimension limit are still compressed on \
        this PC. Terms: tinypng.com/terms"
    );
    let tinify = Group::titled(tr!("Tinify 云端", "Tinify cloud"))
        .toggle(
            "cloud",
            tr!("上传到 Tinify 压缩", "Compress with Tinify"),
            s.cloud,
        )
        .detail(cloud)
        .secret(
            "key",
            tr!("API 密钥", "API key"),
            has_key,
            tr!("贴上后按 Enter", "Paste your key and press Enter"),
        )
        .detail(&count.unwrap_or_default())
        // One that is there can be taken away whatever is chosen.
        .enabled(s.cloud || has_key)
        .note(note);
    Page::new().group(saves).group(tinify)
}

pub fn set(state: &mut State, id: &str, value: &Value) -> Result<(), String> {
    if !state.keeps {
        return Err(UNREAD.into());
    }
    match (id, value) {
        ("place", Value::Chosen(place)) => state.settings.replace = place == "replace",
        ("cloud", Value::On(on)) => state.settings.cloud = *on,
        ("key", Value::Text(key)) => {
            let key = key.trim();
            if !key.is_empty() && !key_ok(key) {
                return Err(tr!(
                    "这不像 Tinify 的密钥：只能是英文字母、数字和符号",
                    "That doesn’t look like a Tinify key. A key has only letters, numbers, and symbols."
                ).into());
            }
            state.settings.key = key.into();
            // What is typed in an older panel is over.
            state.key_draft.clear();
            state.key_editing = key.is_empty();
        }
        _ => {}
    }
    Ok(())
}
