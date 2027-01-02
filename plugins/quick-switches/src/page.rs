//! The settings in 我的扩展.

use ft_plugin_guest::core::settings::{Group, Page, Value};
use lang::tr;

use crate::kept::Kept;

const SCREEN: &str = "screen";
const TASKBAR: &str = "taskbar";

pub fn of(kept: &Kept) -> Page {
    let awake = Group::titled(tr!("保持唤醒", "Keep Awake"))
        .toggle(SCREEN, tr!("屏幕也保持亮着", "Keep the display on"), kept.screen)
        .detail(tr!(
            "关掉后，屏幕照常熄灭，电脑仍然不睡眠。合上笔记本的盖子，电脑照常睡眠",
            "When off, the display turns off as usual but your PC stays awake. Closing a laptop’s lid still puts it to sleep"
        ));
    let dark = Group::titled(tr!("深色外观", "Dark Appearance"))
        .toggle(
            TASKBAR,
            tr!(
                "任务栏和开始菜单一起切换",
                "Include the taskbar and Start menu"
            ),
            kept.taskbar,
        )
        .detail(tr!(
            "关掉后，只切换应用的外观",
            "When off, only the appearance of apps changes"
        ));
    Page::new().group(awake).group(dark)
}

/// Whether there is such a row and it takes this.
pub fn set(kept: &mut Kept, id: &str, value: &Value) -> bool {
    let (Some(on), SCREEN | TASKBAR) = (value.on(), id) else {
        return false;
    };
    *(if id == SCREEN {
        &mut kept.screen
    } else {
        &mut kept.taskbar
    }) = on;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_set_is_what_the_page_shows() {
        let mut kept = Kept::default();
        assert!(
            set(&mut kept, SCREEN, &Value::On(false)) && !set(&mut kept, "x", &Value::On(true))
        );
        assert_eq!((kept.screen, kept.taskbar), (false, true));
        assert_eq!(of(&kept).check(0), Ok(()));
        lang::with(lang::Lang::En, || {
            assert!(!lang::has_chinese(&format!("{:?}", of(&kept))))
        });
    }
}
