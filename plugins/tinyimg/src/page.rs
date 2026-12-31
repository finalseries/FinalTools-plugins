//! The plug-in's page in FinalTools: where the results go, and whether Tinify makes them. How hard to press is not here: it is
//! chosen with the pictures there, and those are done again with it.

use ft_plugin_guest::core::settings::{Group, Page, Value};

use crate::state::State;
use crate::tinify::key_ok;

/// Where the results go, by the ids that the panel's buttons have as well.
const PLACES: [(&str, &str); 2] = [("beside", "原图旁边"), ("replace", "替换原图")];

pub const BESIDE: &str = "另存为 <名>.min，原图不动";
pub const REPLACE: &str = "原图移到回收站，可以从那里还原";

/// Why nothing can be changed.
const UNREAD: &str = "FinalTools 读不到之前的设置，现在改了也留不住。请重新打开 FinalTools 再试";

pub fn page(state: &State) -> Page {
    let s = &state.settings;
    let (place, meaning) = match s.replace {
        true => ("replace", REPLACE),
        false => ("beside", BESIDE),
    };
    let saves = Group::new()
        .segments("place", "压好的图片存到", &PLACES, place)
        .detail(meaning);
    let has_key = key_ok(&s.key);
    let cloud = match (s.cloud, has_key) {
        (true, true) => "图片会上传，在它的服务器上最多保留 48 小时；画质由它决定",
        (true, false) => "还没有密钥，图片先在本机压缩，不会上传",
        (false, _) => "关着时图片不会离开这台电脑",
    };
    let count = state.cloud_count.as_ref().filter(|c| c.key == s.key);
    let count = count.map(|c| format!("本月已用 {} 次", c.times));
    let tinify = Group::titled("Tinify 云端")
        .toggle("cloud", "上传到 Tinify 压缩", s.cloud)
        .detail(cloud)
        .secret("key", "API 密钥", has_key, "贴上后按 Enter")
        .detail(&count.unwrap_or_default())
        // One that is there can be taken away whatever is chosen.
        .enabled(s.cloud || has_key)
        .note(
            "密钥在 tinify.com 申请，每月 500 次免费，加密保存在这台电脑上。写了大小或边长限制的图片仍在本机压缩。\
            条款：tinypng.com/terms",
        );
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
                return Err("这不像 Tinify 的密钥：只能是英文字母、数字和符号".into());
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
