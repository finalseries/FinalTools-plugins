//! Every word a person can see or hear, in one place (AS-REQ-143, C10), in Chinese and in English.
//! `crates/lang/tests/every_text.rs` looks through the other files for what is in Chinese alone.

use gpui::SharedString;

use crate::status::{Problem, State};

/// One text in both languages. `{}` stands for what [`Word::with`] is given, in order, and `[file|files]` in the English for
/// the one that goes with the number before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Word {
    zh: &'static str,
    en: &'static str,
}

impl Word {
    const fn new(zh: &'static str, en: &'static str) -> Word {
        lang::check(zh, en);
        Word { zh, en }
    }

    pub fn text(self) -> SharedString {
        let text = match lang::current() {
            lang::Lang::Zh => self.zh,
            lang::Lang::En => self.en,
        };
        #[cfg(feature = "trial")]
        if crate::trial::is_pseudo() {
            return pseudo(text).into();
        }
        text.into()
    }

    /// The text with `parts` in the places of its `{}`.
    pub fn with(self, parts: &[&str]) -> SharedString {
        let text = self.text();
        let mut pieces = text.split("{}");
        let first = parts.first().copied().unwrap_or_default();
        let mut out = String::new();
        counted(pieces.next().unwrap_or_default(), first, &mut out);
        for (n, piece) in pieces.enumerate() {
            let part = parts.get(n).copied().unwrap_or_default();
            out.push_str(part);
            counted(piece, part, &mut out);
        }
        out.into()
    }
}

/// Adds `piece`, of whose `[one|many]` only what goes with `number` is left.
fn counted(mut piece: &str, number: &str, out: &mut String) {
    while let Some((before, rest)) = piece.split_once('[') {
        let Some((choice, after)) = rest.split_once(']') else {
            break;
        };
        out.push_str(before);
        let (one, many) = choice.split_once('|').unwrap_or((choice, choice));
        out.push_str(if number == "1" { one } else { many });
        piece = after;
    }
    out.push_str(piece);
}

/// Every text has a mark at both ends and is half as long again, so that what is not from here, or has no room, is seen.
#[cfg(feature = "trial")]
fn pseudo(text: &str) -> String {
    let long = text.chars().count().div_ceil(2);
    let more: String = "·~".chars().cycle().take(long).collect();
    format!("⟦{text}{more}⟧")
}

macro_rules! words {
    ($($(#[$of:meta])* $name:ident = $zh:literal, $en:literal;)+) => {
        $($(#[$of])* pub const $name: Word = Word::new($zh, $en);)+
        #[cfg(test)]
        const ALL: &[(&str, Word)] = &[$((stringify!($name), $name)),+];
    };
}

words! {
    NAME = "活动统计", "Activity Stats";

    // How it is.
    NOT_STARTED = "尚未开始", "Not started";
    RECORDING = "记录中", "Recording";
    PAUSED = "已暂停", "Paused";
    UNABLE = "无法记录", "Can’t record";
    ATTENTION = "需要注意", "Needs attention";
    /// What the icon says.
    TIP = "活动统计：{}", "Activity Stats: {}";
    TIP_ATTENTION = "活动统计：{}，需要注意", "Activity Stats: {}, needs attention";
    STATE_IS = "状态：{}", "Status: {}";

    // What is done about it.
    OPEN = "打开活动统计", "Open Activity Stats";
    START = "开始记录", "Start Recording";
    PAUSE = "暂停记录", "Pause Recording";
    CONTINUE = "继续记录", "Resume Recording";
    // Where there is hardly any room, beside the state.
    START_SHORT = "开始", "Start";
    PAUSE_SHORT = "暂停", "Pause";
    CONTINUE_SHORT = "继续", "Resume";
    END = "结束活动统计", "Quit Activity Stats";

    // Beside the icon.
    GOES_ON = "活动统计还在运行", "Activity Stats is still running";
    GOES_ON_WHAT = "它留在任务栏右边的图标里。要结束时，右键点击图标，选“结束活动统计”。", "It’s in the notification area of the taskbar. To quit, right-click its icon and choose Quit Activity Stats.";
    OPEN_TO_SEE = "打开活动统计看看可以怎么做。", "Open Activity Stats to see what you can do.";

    // The pages.
    PAGES = "页面", "Pages";
    OVERVIEW = "概览", "Overview";
    SETTINGS = "设置", "Settings";
    PRIVACY = "隐私说明", "Privacy";
    ABOUT = "关于", "About";
    NOW_IS = "现在显示的是“{}”", "Now showing “{}”";

    // The first page.
    WELCOME = "开始之前", "Before You Start";
    WELCOME_WHAT = "活动统计只数次数和时间。你选“开始记录”之前，它什么都不记录。", "Activity Stats only counts presses, clicks, and time. It records nothing until you choose Start Recording.";
    WILL_RECORD = "会记录什么", "What it records";
    NEVER_RECORDS = "绝不记录什么", "What it never records";
    WHERE_DATA = "数据放在哪里", "Where your data is";
    HOW_TO_STOP = "怎么暂停和删除", "How to pause and delete";
    HOW_TO_STOP_WHAT = "随时可以在窗口或任务栏图标的右键菜单里暂停，暂停后不会自己恢复。移除活动统计时，会问你要不要一起删除数据。", "You can pause at any time in the window or from the taskbar icon’s menu. It never resumes by itself. When you remove Activity Stats, you’re asked whether to delete your data as well.";
    NOT_NOW = "先不要", "Not Now";

    // What is recorded, and what is not. The privacy page and the first one say the same.
    RECORDS_INPUT = "整台电脑的按键、点击和滚轮次数，以及鼠标移动的距离，最细到每小时", "Key presses, clicks, scrolling, and mouse distance for the whole PC, by the hour at the finest";
    RECORDS_KEYS = "每个键一天按了几次，只算整台电脑，不分应用，也不分时间", "How many times each key was pressed in a day, for the whole PC only, not by app or time of day";
    RECORDS_APPS = "每个应用一天的使用时间和输入总数，以及应用的名称和位置", "Each app’s time in use and input total per day, with the app’s name and location";
    RECORDS_PC = "使用时间、开机时间和网络流量，最细到每小时；每次开机、关机、睡眠和暂停的时间，精确到分钟", "Time in use, uptime, and network traffic by the hour; when the PC started, shut down, slept, or recording was paused, to the minute";
    NEVER_TEXT = "你打的文字、按键的先后顺序，以及每次按键的时间", "What you type, the order of keys, and the time of each press";
    NEVER_BY_APP = "在某个应用里按过哪些键", "Which keys you pressed in an app";
    NEVER_CONTENT = "窗口标题、网址、剪贴板、屏幕内容和鼠标的位置", "Window titles, web addresses, the clipboard, what’s on the screen, and where the mouse is";
    NEVER_ONLINE = "不连接网络，也不把任何数据传出去", "It never goes online and never sends any data";
    DATA_PLACE = "数据只放在这台电脑上：{}", "Your data stays on this PC: {}";

    // The overview.
    NOT_YET = "这是测试版本：按键、点击、滚动和光标移动距离已经会计数，其他统计还在制作。", "This is a test version. It counts key presses, clicks, scrolling, and pointer distance. The other statistics are still being made.";
    NOT_STARTED_WHAT = "你还没有同意记录，所以什么都没有记录。想开始时，随时可以按“开始记录”。", "You haven’t agreed to recording, so nothing is recorded. You can start at any time with Start Recording.";
    RECORDING_WHAT = "从你开始或继续的那一刻起记录。", "It records from the moment you started or resumed.";
    PAUSED_WHAT = "现在什么都不记录。暂停的这段时间以后会显示为“未记录”，不会补算。要继续时按“继续记录”。", "Nothing is recorded now. This time will show as “Not recorded” and isn’t filled in later. To go on, choose Resume Recording.";
    UNABLE_WHAT = "你选了记录，但现在做不到。原因写在上方。", "You chose to record, but it isn’t possible now. The reason is at the top.";

    // What was counted today.
    TODAY = "今天", "Today";
    KEYS_TODAY = "按键", "Key Presses";
    CLICKS_TODAY = "点击", "Clicks";
    SCROLLS_TODAY = "滚动", "Scrolling";
    DISTANCE_TODAY = "光标移动距离（估计值）", "Pointer Distance (Estimate)";
    KEYS_ARE = "按住不放只算一次。", "Holding a key down counts once.";
    CLICKS_ARE = "左键 {} · 右键 {} · 中键 {} · 后退键 {} · 前进键 {}", "Left {} · Right {} · Middle {} · Back {} · Forward {}";
    SCROLLS_ARE = "向上 {} · 向下 {} · 向左 {} · 向右 {}", "Up {} · Down {} · Left {} · Right {}";
    DISTANCE_IS = "按各个屏幕向 Windows 报告的尺寸换算。", "Worked out from the size each screen reports to Windows.";
    NOTCHES = "{} 格", "{} [notch|notches]";
    METRES = "{} 米", "{} m";
    KILOMETRES = "{} 公里", "{} km";
    UNHEARD = "无法计数的时间", "Time That Couldn’t Be Counted";
    UNHEARD_KEYBOARD = "键盘 {} 分钟", "Keyboard {} min";
    UNHEARD_MOUSE = "鼠标 {} 分钟", "Mouse {} min";
    UNHEARD_IS = "这些时间 Windows 没有提供输入，通常是因为最前面的窗口权限较高。上面的数字只含计到的部分，没有补算。", "Windows didn’t provide input during this time, usually because the window in front has higher permissions. The numbers above are only what was counted, and nothing is filled in.";

    // What there is to be told.
    NOTICES = "通知", "Notices";
    DISMISS = "知道了", "Dismiss";
    RETRY = "重试", "Try Again";
    KEEP_PAUSED = "保持暂停", "Keep Paused";
    STATE_UNREAD = "读不出上次是在记录还是暂停", "Couldn’t read whether recording was paused";
    STATE_UNREAD_WHAT = "已经先暂停，现在什么都不记录。请选“继续记录”或“保持暂停”。读不出来的文件会另外留一份。", "It’s paused for now, and nothing is recorded. Choose Resume Recording or Keep Paused. A copy of the unreadable file is kept.";
    NO_KEYBOARD = "Windows 没有提供键盘输入", "Windows isn’t providing keyboard input";
    NO_KEYBOARD_WHAT = "按键现在无法计数，这段时间会标成“输入未记录”。其他统计不受影响。每 30 秒会再试一次，恢复后自动接着计数。", "Key presses can’t be counted now, and this time is marked as “Input not recorded.” Other statistics aren’t affected. It tries again every 30 seconds, and counting goes on once it’s back.";
    NO_MOUSE = "Windows 没有提供鼠标输入", "Windows isn’t providing mouse input";
    NO_MOUSE_WHAT = "点击、滚动和移动距离现在无法计数，这段时间会标成“输入未记录”。其他统计不受影响。每 30 秒会再试一次，恢复后自动接着计数。", "Clicks, scrolling, and distance can’t be counted now, and this time is marked as “Input not recorded.” Other statistics aren’t affected. It tries again every 30 seconds, and counting goes on once it’s back.";
    STATE_NOT_SAVED = "记录状态没有保存下来", "Couldn’t save the recording status";
    STATE_NOT_SAVED_WHAT = "你选的状态已经生效，但下次启动时可能不会维持。每 10 秒会再试一次。请检查磁盘空间，以及数据文件夹能不能写入。", "The status you chose is in effect but may not last after the next start. It tries again every 10 seconds. Check the free space and whether the data folder can be written to.";
    NOT_SAVED = "记录的进度没有保存下来", "Couldn’t save the recording progress";
    NOT_SAVED_WHAT = "已经保存的内容不受影响。如果这时意外结束，下次写出的可能少记的时间会比较长。每 10 秒会再试一次。请检查磁盘空间，以及数据文件夹能不能写入。", "What’s already saved isn’t affected. If Activity Stats quits unexpectedly now, the time that may be missing will be longer. It tries again every 10 seconds. Check the free space and whether the data folder can be written to.";
    STATS_LATER = "统计数据来自更新的版本", "Your statistics are from a newer version";
    STATS_LATER_WHAT = "现在什么都不记录，文件没有改动。请在 FinalTools 的扩展商店更新活动统计。", "Nothing is recorded now, and the files weren’t changed. Update Activity Stats in the FinalTools extension store.";
    STATS_DAMAGED = "统计数据读不出来", "Couldn’t read your statistics";
    STATS_DAMAGED_WHAT = "现在什么都不记录，文件没有改动。", "Nothing is recorded now, and the files weren’t changed.";
    STATS_MISSING = "找不到统计数据", "Couldn’t find your statistics";
    STATS_MISSING_WHAT = "以前有记录，但文件不在了，所以现在什么都不记录。如果是你移走的，放回原处后会自动接着用。", "There were statistics before, but the files are gone, so nothing is recorded now. If you moved them, put them back and it goes on with them.";
    STATS_NOT_CONVERTED = "统计数据没有转换成新的格式", "Couldn’t convert your statistics to the new format";
    STATS_NOT_CONVERTED_WHAT = "现在什么都不记录，原来的文件没有改动。每分钟会再试一次。请检查磁盘空间，以及数据文件夹能不能写入。", "Nothing is recorded now, and the original files weren’t changed. It tries again every minute. Check the free space and whether the data folder can be written to.";
    STATS_BUSY = "统计数据打不开", "Couldn’t open your statistics";
    STATS_BUSY_WHAT = "可能有别的程序正在使用它，或者磁盘没有回应。这段时间会显示为“未记录”。能打开之后会自动接着记录。", "Another app may be using them, or the disk isn’t responding. This time will show as “Not recorded.” Recording goes on once they can be opened.";
    STATS_CHANGED = "统计数据被移走或改动了", "Your statistics were moved or changed";
    STATS_CHANGED_WHAT = "活动统计运行的时候，有别的程序动了文件。之后的内容还留在内存里，没有保存。如果是你移走的，放回原处后会自动接着保存。", "Another app touched the files while Activity Stats was running. What came after that is only in memory and isn’t saved. If you moved them, put them back and saving goes on.";
    STATS_NOT_SAVED = "统计没有保存下来", "Couldn’t save your statistics";
    STATS_NOT_SAVED_WHAT = "{}{} 之后的内容还没有保存，先留在内存里。已经保存的不受影响。每 15 秒会再试一次。", "{} What came after {} isn’t saved yet and is only in memory. What’s already saved isn’t affected. It tries again every 15 seconds.";
    WHY_FULL = "磁盘空间不够。", "The disk is full.";
    WHY_DENIED = "数据文件夹不能写入。", "The data folder can’t be written to.";
    WHY_BUSY = "别的程序正在使用文件。", "Another app is using the files.";
    WHY_OTHER = "写入时出错（代码 {}）。", "An error came up while saving (code {}).";
    CLOCK_DOUBT = "这台电脑的时间可能不对", "This PC’s clock may be wrong";
    CLOCK_DOUBT_WHAT = "显示的时间和实际经过的时间对不上。现在照样记录，但会标成“时间存疑”。时间改正后会自动恢复；如果现在的时间就是对的，请按“时间没有错”。", "The time shown doesn’t match the time that has passed. Recording goes on, but it’s marked as “Time in doubt.” This ends once the clock is corrected. If the time is right as it is, choose The Time Is Right.";
    CLOCK_RIGHT = "时间没有错", "The Time Is Right";
    NO_COPIES = "好几天没有留下自动副本", "No automatic copies for several days";
    NO_COPIES_WHAT = "统计照常保存，但万一文件损坏，就没有最近的副本可以用。请检查磁盘空间，以及数据文件夹能不能写入。", "Your statistics are still being saved, but if the files get damaged there’s no recent copy to use. Check the free space and whether the data folder can be written to.";
    CHOOSE_WHAT = "可以改用自动副本，或者保留现在的文件、重新开始记录。", "You can use an automatic copy, or keep the files as they are and start over.";
    CHOOSE_NONE = "没有完整的自动副本可以用，只能保留现在的文件、重新开始记录。", "There’s no complete automatic copy to use. You can only keep the files as they are and start over.";
    CHOOSE_FAILED = "刚才没有换成，文件没有改动。请再试一次。", "That didn’t work, and the files weren’t changed. Try again.";
    CHOOSE = "选择怎么处理…", "Choose What to Do…";
    USE_COPY = "改用自动副本…", "Use an Automatic Copy…";
    START_ANEW = "重新开始…", "Start Over…";
    LATER = "先不处理", "Not Now";
    KEPT_AS = "换下来的文件都留在 {}，没有改动。", "The files that were replaced are kept in {}, unchanged.";
    LOST = "上次结束时，{} 到 {} 的内容没有保存下来。", "When Activity Stats quit last time, what was recorded between {} and {} couldn’t be saved.";
    SETTINGS_UNREAD = "读不出设置", "Couldn’t read the settings";
    SETTINGS_UNREAD_WHAT = "已经使用默认值：外观跟随 Windows，不随 FinalTools 启动。记录不受影响。读不出来的文件在下次改设置时会另外留一份。", "The defaults are used: the appearance follows Windows, and it doesn’t start with FinalTools. Recording isn’t affected. A copy of the unreadable file is kept when you next change a setting.";
    SETTINGS_NOT_SAVED = "设置没有保存下来", "Couldn’t save the settings";
    SETTINGS_NOT_SAVED_WHAT = "你改的设置已经生效，但重新启动后可能不会维持。每 10 秒会再试一次。", "What you changed is in effect but may not last after a restart. It tries again every 10 seconds.";
    NO_ICON = "任务栏图标显示不出来", "The taskbar icon can’t be shown";
    NO_ICON_WHAT = "所以这个窗口会留着。现在关闭窗口只会缩到任务栏，不会停止记录。图标恢复后就和平常一样。", "So this window stays. Closing it now only minimizes it and doesn’t stop recording. Once the icon is back, it works as usual.";
    ENDED_BADLY = "上次没有正常结束。{} 到 {} 之间，可能有没记到的内容。", "Activity Stats quit unexpectedly last time. Something may be missing between {} and {}.";
    ENDED_BADLY_UNKNOWN = "上次没有正常结束，而且读不出是什么时候。{} 之前可能有没记到的内容。", "Activity Stats quit unexpectedly last time, and the time couldn’t be read. Something may be missing before {}.";
    ENDED_BADLY_IDLE = "上次没有正常结束。当时没有在记录，所以没有少记的内容。", "Activity Stats quit unexpectedly last time. It wasn’t recording then, so nothing is missing.";
    WILL_STOP = "关闭窗口后，记录也会停止，因为 FinalTools 没有允许它留在后台。", "Recording stops when you close this window, because FinalTools doesn’t let it stay in the background.";
    CANNOT_STAY = "关闭窗口后，记录也会停止。这个版本的 FinalTools 不能让它留在后台，更新 FinalTools 之后就可以。", "Recording stops when you close this window. This version of FinalTools can’t keep it in the background. Update FinalTools to do so.";
    ALLOW = "允许留在后台", "Allow in Background";
    NEWS_GIVEN_UP = "还有 {} 条消息没有读出来。", "{} more [message wasn’t|messages weren’t] read out.";

    // The settings.
    RUNNING = "运行", "Running";
    WITH_HOST = "随 FinalTools 启动", "Start with FinalTools";
    WITH_HOST_WHAT = "FinalTools 启动时在后台开始，不显示窗口。登录 Windows 后，要等 FinalTools 启动，才会开始记录；FinalTools 也要设为登录时启动。", "Starts in the background with FinalTools, without a window. After you sign in to Windows, recording begins only once FinalTools has started, so FinalTools needs to start at sign-in as well.";
    BACKGROUND = "关闭窗口后继续运行", "Keep running after the window closes";
    BACKGROUND_IS = "已经允许。想关掉时，到 FinalTools 的扩展设置里改。", "Allowed. To turn it off, go to the extension’s settings in FinalTools.";
    BACKGROUND_NOT = "没有允许。关闭窗口后，记录也会停止。", "Not allowed. Recording stops when you close the window.";
    BACKGROUND_NONE = "这个版本的 FinalTools 没有这项功能。关闭窗口后，记录也会停止。", "This version of FinalTools doesn’t have it. Recording stops when you close the window.";
    BACKGROUND_ASKS = "正在等 FinalTools 回应。", "Waiting for FinalTools.";
    BACKGROUND_FIRST = "你同意记录之后才能留在后台。", "It can stay in the background once you agree to recording.";
    APPEARANCE = "外观", "Appearance";
    APPEARANCE_WHAT = "Windows 使用对比主题时，以对比主题为准。界面语言跟随 FinalTools。", "A Windows contrast theme always comes first. The language follows FinalTools.";
    SYSTEM = "跟随 Windows", "Use Windows setting";
    LIGHT = "浅色", "Light";
    DARK = "深色", "Dark";
    DIAGNOSTICS = "诊断", "Diagnostics";
    LOG = "诊断记录", "Diagnostic log";
    LOG_WHAT = "只有发生了什么的代号、时间和程序版本，没有按键、应用、账号或文件的名称。最多 10 MB，满了先删最旧的。", "Only codes for what happened, times, and the app version. No keys and no names of apps, accounts, or files. At most 10 MB, and the oldest entries go first.";
    LOG_IS = "现在有 {} 个文件，共 {}。", "Now {} [file|files], {}.";
    LOADING = "正在读取…", "Loading…";
    UNAVAILABLE = "无法取得", "Not available";
    LOG_CLEAR = "清除…", "Clear…";
    INFO = "诊断信息", "Diagnostic information";
    INFO_WHAT = "回报问题时用。先让你看过全部内容，再复制。", "For reporting a problem. You see all of it before it’s copied.";
    INFO_COPY = "复制诊断信息…", "Copy Diagnostic Information…";

    // What is asked.
    CANCEL = "取消", "Cancel";
    COPY_ASK = "要改用哪一份自动副本？", "Which automatic copy do you want to use?";
    COPY_ASK_WHAT = "会从这份副本接着记录。{} 之后保存过的内容，副本里没有。", "Recording goes on from this copy. It doesn’t have what was saved after {}.";
    COPIES = "自动副本", "Automatic copies";
    COPY_IS = "{}：{} 天，按键 {} 次，点击 {} 次，使用 {}", "{}: {} [day|days], {} key [press|presses], {} [click|clicks], {} in use";
    HOURS = "{} 小时 {} 分", "{} hr {} min";
    COPY_CONFIRM = "改用这一份", "Use This Copy";
    ANEW_ASK = "要重新开始记录吗？", "Start over?";
    ANEW_ASK_WHAT = "会从零开始，活动统计不再显示以前的内容。", "It starts from zero, and Activity Stats no longer shows what was there before.";
    ANEW_CONFIRM = "重新开始", "Start Over";
    FILES_STAY = "现在的文件会留在 {} 里，不会改动，也不会删除。", "The files there are now stay in {}. They aren’t changed or deleted.";
    LEAVE_ASK = "还有内容没有保存，仍要结束吗？", "Some statistics aren’t saved. Quit anyway?";
    LEAVE_ASK_WHAT = "{} 到 {} 的内容还没有保存下来，现在结束就会少掉。返回的话会继续记录，也会继续试着保存。", "What was recorded between {} and {} isn’t saved, and it’s lost if you quit now. If you go back, recording and saving go on.";
    RETURN = "返回", "Go Back";
    ABANDON = "放弃并结束", "Discard and Quit";
    LOG_ASK = "要清除诊断记录吗？", "Clear the diagnostic log?";
    LOG_ASK_WHAT = "会永久删除所有诊断记录。统计、状态和设置不受影响。", "This permanently deletes all diagnostic logs. Statistics, status, and settings aren’t affected.";
    LOG_CONFIRM = "清除", "Clear Log";
    LOG_CLEARED = "诊断记录已经清除。", "The diagnostic log was cleared.";
    LOG_NOT_CLEARED = "诊断记录没有全部清除。可能有别的程序正在使用它，请稍后再试。", "Couldn’t clear all of the diagnostic log. Another app may be using it. Try again later.";
    INFO_ASK = "要复制这些诊断信息吗？", "Copy this diagnostic information?";
    INFO_ASK_WHAT = "复制到剪贴板的就是下面这些字，一字不差。", "The text below is exactly what goes to the clipboard.";
    INFO_TEXT = "诊断信息的内容", "The diagnostic information";
    COPY = "复制", "Copy";
    INFO_COPIED = "诊断信息已经复制。", "The diagnostic information was copied.";
    INFO_NOT_COPIED = "没有复制成功。可能有别的程序正在使用剪贴板，请再试一次。", "Couldn’t copy. Another app may be using the clipboard. Try again.";

    // The information for a report.
    INFO_PROGRAM = "活动统计 {}，Windows 组建 {}", "Activity Stats {}, Windows build {}";
    INFO_LINE = "{}：{}", "{}: {}";
    INFO_STATE = "状态", "Status";
    INFO_PROBLEMS = "问题代号", "Problem codes";
    INFO_NONE = "没有", "None";
    INFO_LOG = "诊断记录：{} 个文件，{}。最后的部分：", "Diagnostic log: {} [file|files], {}. The end of it:";
    INFO_NO_LOG = "诊断记录无法取得。", "The diagnostic log isn’t available.";
    ON = "开", "On";
    OFF = "关", "Off";

    // The privacy page.
    PRIVACY_TEST = "这是测试版本：下面写的是活动统计会记录的内容，其中应用、使用时间、开机时间和网络流量还没有接上。现在保存的是按键、点击、滚动和移动距离，哪些时间在记录、哪些时间无法计数，你选的状态、设置、运行到什么时候和诊断记录。", "This is a test version. Below is what Activity Stats is made to record. Apps, time in use, uptime, and network traffic aren’t connected yet. For now it keeps key presses, clicks, scrolling, and distance; when it was recording and when input couldn’t be counted; the status you choose, your settings, how long it ran, and the diagnostic log.";
    HOW_LONG = "保留多久", "How long it’s kept";
    HOW_LONG_WHAT = "一直保留，直到你删除。移除活动统计时可以选择一起删除；也可以先结束活动统计，再自己删除上面的文件夹。", "Until you delete it. You can have it deleted when you remove Activity Stats. You can also quit Activity Stats and delete the folder above yourself.";
    HOW_SAVED = "次数和时间大约每分钟保存一次，每个键的次数每小时保存一次。意外结束时，会少掉还没保存的部分。", "Counts and times are saved about every minute, and the count of each key every hour. If Activity Stats quits unexpectedly, what wasn’t saved yet is lost.";
    HOW_COPIED = "有记录的日子会自动留一份副本，最多留最近 3 份，放在同一个文件夹里。它们能应付文件损坏，但磁盘坏掉时会一起不见。", "On days with something recorded it makes an automatic copy. The latest 3 are kept in the same folder. They help when a file is damaged, but not when the disk fails.";
    WHO_CAN_READ = "谁能读到", "Who can read it";
    WHO_CAN_READ_WHAT = "数据没有加密。能用你的 Windows 账号运行程序的人，就能读取。", "The data isn’t encrypted. Anyone who can run apps with your Windows account can read it.";
    KEYS_SHOW = "每天各键的次数不含先后顺序，但看得出那天用过哪些键。", "The daily count of each key has no order, but it shows which keys were used that day.";
    PASSWORDS_TOO = "输入密码时，各键的次数也会增加，因为活动统计不知道你正在输入密码。不想算进去，可以先暂停。", "Keys you press for a password are counted too, as Activity Stats can’t tell that it’s a password. If you don’t want that, pause it first.";
    OTHERS_TOO = "次数里可能包含远程控制和自动化工具送出的输入。", "The counts may include input sent by remote control and automation tools.";
    NOT_PRIVATE = "数据文件夹的权限没有设好，这台电脑上的其他账号可能也读得到。", "The data folder’s permissions couldn’t be set, so other accounts on this PC may be able to read it.";
    ONLINE = "网络", "Network";
    ONLINE_WHAT = "活动统计的程序从不连接网络，也不开放任何端口。商店列表和扩展更新由 FinalTools 自己联网取得。", "Activity Stats never connects to a network and never opens a port. FinalTools itself goes online for the store and for extension updates.";

    // The page about the program.
    VERSION = "版本 {}", "Version {}";
    NEW_VERSION = "取得新版本", "Getting a new version";
    NEW_VERSION_WHAT = "新版本在 FinalTools 的扩展商店里更新。活动统计自己不会检查有没有新版本。", "New versions come from the extension store in FinalTools. Activity Stats doesn’t check for them itself.";
    RIGHTS = "权限", "Permissions";
    RIGHTS_WHAT = "只用一般权限运行。没有安装服务、驱动或计划任务，也不会要求管理员权限。", "It runs with standard permissions only. It installs no services, drivers, or scheduled tasks, and never asks for administrator permission.";

    // A page that broke down.
    PAGE_FAILED = "“{}”显示不出来", "Couldn’t show “{}”";
    PAGE_FAILED_WHAT = "其他页面、任务栏图标和记录不受影响。可以再试一次。", "Other pages, the taskbar icon, and recording aren’t affected. You can try again.";

    // The window's own buttons.
    MINIMIZE = "最小化", "Minimize";
    MAXIMIZE = "最大化", "Maximize";
    AS_BEFORE = "还原", "Restore";
    CLOSE = "关闭", "Close";

    // Why it does not run.
    ELEVATED = "活动统计只能用一般权限运行，现在的权限来自 FinalTools。请结束 FinalTools，再用一般方式启动它，不要选“以管理员身份运行”。\n\n这次没有记录，也没有改动任何数据。", "Activity Stats runs only with standard permissions, and it got these from FinalTools. Quit FinalTools, then open it normally, without Run as administrator.\n\nNothing was recorded, and no data was changed.";
    RIGHTS_UNKNOWN = "读不出现在的权限，所以活动统计没有启动。它只能用一般权限运行。请重新启动 FinalTools 再试。\n\n这次没有记录，也没有改动任何数据。", "Activity Stats didn’t start because its permissions couldn’t be read. It runs only with standard permissions. Restart FinalTools and try again.\n\nNothing was recorded, and no data was changed.";
    TOO_OLD = "活动统计需要 Windows 11 24H2（组建 26100）或更新的版本。这台电脑是组建 {}。", "Activity Stats requires Windows 11 version 24H2 (build 26100) or later. This PC has build {}.";
    NOT_X64 = "活动统计只能在 x64 的电脑上运行。", "Activity Stats runs only on x64 PCs.";
    NO_PLACE = "找不到存放数据的位置，活动统计没有启动。", "Couldn’t find the place for its data, so Activity Stats didn’t start.";
    NOT_OWN = "活动统计没有启动：{} 的权限没有设好，这台电脑上的其他账号可能读得到里面的数据，或者它只是通往别处的链接。\n\n请把这个文件夹移到别的地方，再打开活动统计，它会另外建一个。", "Activity Stats didn’t start: the permissions of {} couldn’t be set, so other accounts on this PC may be able to read your data, or it’s only a link to another folder.\n\nMove that folder somewhere else, then open Activity Stats again. It makes a new one.";
    NO_WINDOW = "窗口打不开。请再试一次；如果还是不行，重新启动 FinalTools。", "Couldn’t open the window. Try again, and if it still doesn’t work, restart FinalTools.";
    OPEN_ALREADY = "活动统计可能已经在运行，但叫不到它的窗口。请重新启动 FinalTools 再试。", "Activity Stats might already be running, but its window couldn’t be reached. Restart FinalTools and try again.";

    // As it is removed.
    REMOVE_TITLE = "移除活动统计", "Remove Activity Stats";
    REMOVE_DATA = "你的统计、状态、设置和诊断记录怎么处理？", "What should happen to your statistics, status, settings, and diagnostic log?";
    REMOVE_KEEP = "保留", "Keep them";
    REMOVE_KEEP_WHAT = "留在 {}。重新安装后可以接着用，但会先再问你一次要不要记录。", "They stay in {}. If you install it again, it can use them, but it asks you about recording first.";
    REMOVE_DELETE = "一起删除", "Delete them";
    REMOVE_DELETE_WHAT = "永久删除，无法复原。你自己导出或备份到别处的文件不会被删除。", "They’re permanently deleted, and you can’t undo this. Files you exported or backed up elsewhere aren’t deleted.";
    REMOVE = "移除", "Remove";
    REMOVE_GOES_ON = "继续…", "Continue…";
    REMOVE_SURE = "确定要永久删除数据吗？", "Permanently delete your data?";
    REMOVE_SURE_WHAT = "会删除 {} 里活动统计的所有数据，无法复原。你自己导出或备份到别处的文件不会被删除。", "This deletes all Activity Stats data in {}, and you can’t undo it. Files you exported or backed up elsewhere aren’t deleted.";
    REMOVE_SURE_YES = "删除数据并移除", "Delete Data and Remove";
    REMOVE_DELETING = "正在删除数据…", "Deleting your data…";
    REMOVE_LEFT = "有些项目没有删掉", "Some items couldn’t be deleted";
    REMOVE_LEFT_WHAT = "其他的都删掉了。还在 {} 里的：", "Everything else was deleted. Still in {}:";
    REMOVE_LEFT_MORE = "还有 {} 项。", "{} more [item|items].";
    REMOVE_LEFT_UNSURE = "有文件夹读不出来，里面可能还有别的。", "A folder couldn’t be read, so there may be more.";
    REMOVE_OPEN = "活动统计还在运行。请先结束它，再移除。", "Activity Stats is still running. Quit it first, then remove it.";
    REMOVE_KEEPS = "活动统计只在一般权限下才会改动你的数据，现在不是，所以不会删除它们。继续移除的话，数据会留在 {}。\n\n想一起删除，请先取消移除，结束 FinalTools，再用一般方式启动它，然后移除。", "Activity Stats changes your data only with standard permissions, which it doesn’t have now, so your data won’t be deleted. If you continue, your data stays in {}.\n\nTo delete it too, cancel, quit FinalTools, open it normally, and then remove Activity Stats.";
    DONE = "完成", "Done";
}

/// What is wrong, and what it means and can be done about it. Some have it in one.
pub fn of(problem: Problem) -> [Word; 2] {
    match problem {
        Problem::StatsLater => [STATS_LATER, STATS_LATER_WHAT],
        Problem::StatsDamaged => [STATS_DAMAGED, STATS_DAMAGED_WHAT],
        Problem::StatsMissing => [STATS_MISSING, STATS_MISSING_WHAT],
        Problem::StatsNotConverted => [STATS_NOT_CONVERTED, STATS_NOT_CONVERTED_WHAT],
        Problem::StatsBusy => [STATS_BUSY, STATS_BUSY_WHAT],
        Problem::StatsChanged => [STATS_CHANGED, STATS_CHANGED_WHAT],
        Problem::StatsNotSaved => [STATS_NOT_SAVED, STATS_NOT_SAVED_WHAT],
        Problem::ClockDoubt => [CLOCK_DOUBT, CLOCK_DOUBT_WHAT],
        Problem::NoCopies => [NO_COPIES, NO_COPIES_WHAT],
        Problem::StateUnread => [STATE_UNREAD, STATE_UNREAD_WHAT],
        Problem::NoKeyboard => [NO_KEYBOARD, NO_KEYBOARD_WHAT],
        Problem::NoMouse => [NO_MOUSE, NO_MOUSE_WHAT],
        Problem::StateNotSaved => [STATE_NOT_SAVED, STATE_NOT_SAVED_WHAT],
        Problem::NotSaved => [NOT_SAVED, NOT_SAVED_WHAT],
        Problem::SettingsUnread => [SETTINGS_UNREAD, SETTINGS_UNREAD_WHAT],
        Problem::SettingsNotSaved => [SETTINGS_NOT_SAVED, SETTINGS_NOT_SAVED_WHAT],
        Problem::NoIcon => [NO_ICON, NO_ICON_WHAT],
    }
}

pub fn of_state(state: State) -> Word {
    match state {
        State::NotStarted => NOT_STARTED,
        State::Recording => RECORDING,
        State::Paused => PAUSED,
        State::Unable => UNABLE,
    }
}

/// What the one button for recording does.
pub fn of_switch(from: State) -> Word {
    match from {
        State::NotStarted => START,
        State::Recording | State::Unable => PAUSE,
        State::Paused => CONTINUE,
    }
}

/// The same as is shown where there is hardly any room. It is called as always.
pub fn of_switch_short(from: State) -> Word {
    match from {
        State::NotStarted => START_SHORT,
        State::Recording | State::Unable => PAUSE_SHORT,
        State::Paused => CONTINUE_SHORT,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lang::Lang;

    #[test]
    fn each_has_the_same_places_in_both_languages() {
        for (name, word) in ALL {
            let count = |text: &str| text.matches("{}").count();
            assert_eq!(count(word.zh), count(word.en), "{name}");
            assert!(!lang::has_chinese(word.en), "{name}");
        }
    }

    #[test]
    fn what_goes_with_a_number_is_for_that_number() {
        let text = |n: &str| lang::with(Lang::En, || LOG_IS.with(&[n, "1 KB"]));
        assert_eq!(text("1"), "Now 1 file, 1 KB.");
        assert_eq!(text("3"), "Now 3 files, 1 KB.");
    }
}
