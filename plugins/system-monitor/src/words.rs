//! Every word a person can see or hear, in one place (SM-REQ-143, C10): a second language is a second column here. A test
//! looks through the other files for words that are not here.

use gpui::SharedString;

/// One text. `{}` stands for what [`Word::with`] is given, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Word(&'static str);

impl Word {
    pub fn text(self) -> SharedString {
        #[cfg(feature = "trial")]
        if crate::trial::is_pseudo() {
            return pseudo(self.0).into();
        }
        self.0.into()
    }

    /// The text with `parts` in the places of its `{}`.
    pub fn with(self, parts: &[&str]) -> SharedString {
        let text = self.text();
        let mut pieces = text.split("{}");
        let mut out = pieces.next().unwrap_or_default().to_owned();
        for (n, piece) in pieces.enumerate() {
            out.push_str(parts.get(n).copied().unwrap_or_default());
            out.push_str(piece);
        }
        out.into()
    }
}

/// The language for tests: marked at both ends, and half as long again.
#[cfg(any(test, feature = "trial"))]
fn pseudo(text: &str) -> String {
    let more = text.chars().count().div_ceil(2).saturating_sub(2);
    format!("［{text}{}］", "字".repeat(more))
}

macro_rules! words {
    ($($(#[$note:meta])* $name:ident = $text:literal;)+) => {
        $($(#[$note])* pub const $name: Word = Word($text);)+
        #[cfg(test)]
        pub(super) const ALL: &[Word] = &[$($name),+];
    };
}

words! {
    NAME = "系统监控";
    TITLE_ADMINISTRATOR = "系统监控（管理员）";
    ADMINISTRATOR = "管理员";
    ADMINISTRATOR_WHY = "权限来自以管理员身份运行的 FinalTools，关闭这个窗口后就结束。";
    PAGES = "页面";
    NOTICES = "提醒";

    // Buttons.
    CANCEL = "取消";
    DISMISS = "知道了";
    CLOSE = "关闭";
    RETRY = "重试";
    BACK = "返回";
    COPY = "复制";
    LOADING = "正在载入…";
    UNAVAILABLE = "无法取得";
    UNAVAILABLE_WHY = "无法取得：{}";
    READING = "读取中";
    NOT_READ = "未读取";
    NOT_READ_WHY = "未读取：{}";

    // Why a value cannot be had, and no other reasons than these (SM-REQ-323).
    NO_ANSWER = "没有回应";
    LACK_ADMINISTRATOR = "需要管理员身份";
    LACK_DENIED = "Windows 拒绝";
    LACK_ASLEEP = "设备休眠中";
    LACK_SLEEP_UNKNOWN = "无法确认设备是否休眠";
    LACK_NOT_PROVIDED = "这台电脑不提供";
    LACK_UNREASONABLE = "读到的数据不合理";
    LACK_UNKNOWN = "原因不明";
    LEFT_NETWORK = "文件在网络位置";
    LEFT_NOT_HERE = "文件内容还没有下载到这台电脑";

    // Text of others: names, paths, titles.
    BLANK = "（空白）";
    CUT = "已截短";
    MARK = "记号";
    PLAIN = "原文";
    /// Said before a text that could be taken for one of this program's own.
    OUTSIDE_PLAIN = "原文：{}";
    OUTSIDE_MARKED = "含 {} 个记号：{}";
    OUTSIDE_MARKED_AT = "含 {} 个记号，是第 {} 个字：{}";
    OUTSIDE_CUT = "{}，已截短";

    // What the values are.
    PROCESSOR_WHAT = "整台电脑的所有逻辑处理器全部用满是 100%。";
    PRIVATE = "专用工作集";
    PRIVATE_WHAT = "只属于这个进程的实体内存。各进程相加不等于整机使用中的内存。";
    MOVED = "读写";
    MOVED_WHAT = "包含文件、网络和设备，不能和磁盘的速率比较或相加。Windows 不会把所有网络收发都计入，所以网络的部分可能偏低。";
    CLAIMS_WHAT = "说明、公司和版本是文件自己写的，没有经过验证；内容来自目前位于这个路径的文件。";
    COMMAND_WHAT = "这是读取时 Windows 回报的内容。进程可以修改自己的命令行，不能当成启动时的证据。";
    NO_PARENT = "父进程已结束或无法确认";
    YES = "是";
    NO = "不是";
    UNSURE = "无法确认";
    MISSING = "有 {} 项没有计入";
    CARDS_MISSING = "有 {} 张显卡没有计入";
    NO_BATTERY = "没有检测到电池";
    NO_CARD = "没有检测到显卡";
    NO_NETWORK = "没有检测到已连接的网络接口";
    NO_DISK = "没有检测到磁盘";

    // Pages.
    SETTINGS = "设置";
    PRIVACY = "隐私";
    ABOUT = "关于";
    PAGE_FAILED = "“{}”页无法显示";
    PAGE_FAILED_WHY = "这一页发生错误，其他页面和设置不受影响。可以重试；仍然失败时，请到“关于”页复制诊断信息。";

    // Settings.
    GENERAL = "一般";
    APPEARANCE = "外观";
    APPEARANCE_WHAT = "Windows 开启对比主题时，优先使用对比主题。";
    APPEARANCE_SYSTEM = "跟随系统";
    APPEARANCE_LIGHT = "浅色";
    APPEARANCE_DARK = "深色";
    INTERVAL = "更新频率";
    INTERVAL_WHAT = "页面上的数值多久更新一次。";
    INTERVAL_1 = "每 1 秒";
    INTERVAL_2 = "每 2 秒";
    INTERVAL_5 = "每 5 秒";
    DEFAULT_IS = "默认：{}";
    UNSAVED = "尚未保存";
    LOCKED = "设置已锁定，现在不能修改。";
    IS_NOW = "{}，目前是{}";
    LIST = "、";

    RESET = "重置所有设置";
    RESET_WHAT = "让所有设置回到默认值。诊断记录、保留的原件和窗口大小不受影响。";
    RESET_ASK = "重置所有设置？";
    RESET_ASK_WHAT = "所有设置都会回到默认值，而且无法复原。诊断记录、保留的原件和窗口状态不变。";
    RESET_DONE = "所有设置都已回到默认值";
    RESET_FAILED = "没有重置，所有设置都维持原样：{}";

    DATA = "数据";
    LOG = "诊断记录";
    LOG_WHAT = "用来排查系统监控自己的问题，不含命令行、账号、电脑名称或 IP 地址。合计不超过 10 MB，超过时先删最旧的。";
    LOG_IS = "目前 {} 个文件，共 {}";
    LOG_CLEAR = "清除诊断记录";
    LOG_CLEAR_ASK = "清除所有诊断记录？";
    LOG_CLEAR_WHAT = "会删除目前的 {} 个文件，共 {}，无法复原。之后会重新开始记录。";
    LOG_CLEARED = "诊断记录已清除";
    LOG_CLEAR_ALL = "会删除所有诊断记录，无法复原；目前无法取得文件的数量和大小。之后会重新开始记录。";
    LOG_NOT_CLEARED = "没有清除诊断记录：{}";
    LOG_LEFT = "还有 {} 个诊断记录文件没能删除：{}";
    OPEN_FOLDER = "打开所在文件夹";
    OPEN_FOLDER_FAILED = "没能打开文件夹。位置是 {}";
    OPEN_FOLDER_ADMINISTRATOR = "系统监控正以管理员身份运行，无法用一般权限打开文件夹，所以没有打开。位置是 {}";

    KEPT = "保留的原件";
    KEPT_WHAT = "设置无法辨认时，会先另外保留那一份原件，最多 3 份。";
    KEPT_NONE = "目前没有保留的原件";
    KEPT_IS = "{}（{}）";
    KEPT_CLEAR = "清除保留的原件";
    KEPT_CLEAR_ASK = "清除所有保留的原件？";
    KEPT_CLEAR_WHAT = "会删除 {} 份保留的原件，无法复原。目前的设置不变。";
    KEPT_CLEARED = "保留的原件已清除";
    KEPT_CLEAR_ALL = "会删除所有保留的原件，无法复原；目前无法取得数量。目前的设置不变。";
    KEPT_NOT_CLEARED = "没有清除保留的原件：{}";
    KEPT_LEFT = "还有 {} 份原件没能删除：{}";

    // Told at the top.
    ENDED_BADLY = "系统监控上次没有正常结束。设置和其他数据没有因此改变。";
    ENDED_BADLY_HOST = "系统监控上次没有正常结束，可能是 FinalTools 或电脑中断造成的。设置和其他数据没有因此改变。";
    SETTINGS_BUSY = "暂时读不到设置，现在使用默认值，也不能修改设置。会自动再试；已保存的设置没有改变。";
    SETTINGS_BACK = "已经读到设置并套用，可以修改了。";
    SETTINGS_BROKEN = "无法辨认已保存的设置，现在使用默认值。做出选择之前不能修改设置，原来的内容不会改变；也可以先不选，其他功能照常。";
    SETTINGS_NEWER = "已保存的设置可能来自较新的版本，无法辨认，现在使用默认值。做出选择之前不能修改设置，原来的内容不会改变；也可以先不选，其他功能照常。";
    SETTINGS_GONE = "找不到已保存的设置，现在使用默认值。上一份的数据还在，做出选择之前不能修改设置；也可以先不选，其他功能照常。";
    SETTINGS_LOST = "找不到先前的设置，现在使用默认值。历史记录没有改变。";
    USE_PREVIOUS = "使用上一份可用的设置（保存于 {}）";
    USE_PREVIOUS_UNDATED = "使用上一份可用的设置";
    USE_DEFAULTS = "改用默认值";
    PREVIOUS_BUSY = "暂时读不到上一份可用的设置，会自动再试。";
    WILL_DROP = "选择之后，会删掉最旧的保留原件：{}";
    CHOICE_DONE = "设置已套用，可以修改了。";
    CHOICE_DONE_KEPT = "设置已套用，可以修改了。原件保留在 {}";
    CHOICE_NOT_KEPT = "没有套用：无法另外保留原件。{}。原件没有改变，可以再选一次。";
    CHOICE_NOT_SAVED = "没有套用：选择的结果无法保存。{}。原件没有改变，可以再选一次。";
    /// Before the name of a file that was kept, or of the log.
    SAID_WITH_MARK = "{}，{}";
    INVALID = "这些设置的内容不正确，先使用默认值：{}。修改之前，原来的内容会保留。";
    NOT_SAVED = "设置没有保存：{}。没有保存的是：{}。新的值现在照常使用，关闭后就会失去。";
    SAVED = "设置已保存";
    PREVIOUS_BROKEN = "上一份设置的备份无法辨认，已经不会再更新它。目前的设置不受影响。";

    LEAVE_ASK = "还有设置没有保存";
    LEAVE_WHAT = "已经再试过一次，仍然无法保存：{}。没有保存的是：{}。放弃后，它们会回到先前保存的值。";
    LEAVE = "放弃修改并关闭";

    // Why something could not be written or read.
    WHY_FULL = "磁盘已满，请先释放空间";
    WHY_DENIED = "Windows 拒绝访问，请检查文件夹的权限";
    WHY_IN_USE = "文件正被其他程序使用，请稍后再试";
    WHY_TOO_BIG = "设置超过 1 MB";
    WHY_GONE = "找不到存放数据的位置";
    WHY_LATE = "磁盘一直没有回应";
    WHY_OTHER = "Windows 错误 {}";

    // About.
    VERSION = "版本";
    VERSION_IS = "{}（Windows 组建 {}）";
    UPDATE = "取得新版";
    UPDATE_WHAT = "在 FinalTools 的插件商店更新。系统监控自己不会检查新版，也不会连接网络。";
    RIGHTS = "权限";
    RIGHTS_NORMAL = "以一般权限运行。";
    RIGHTS_WHAT = "插件版不提供“以管理员重新打开”：插件的程序文件放在一般权限可以修改的位置，从那里提高权限不安全。需要管理员身份才能读取的内容，会在原位置说明。";
    INFO = "诊断信息";
    INFO_WHAT = "回报问题时可以附上。会先让你看到全部文字，确认后才放进剪贴板。";
    INFO_COPY = "复制诊断信息";
    INFO_PROGRAM = "系统监控 {}，Windows 组建 {}，{}";
    INFO_SETTING = "{}：{}";
    INFO_LOCKED = "设置：已锁定";
    INFO_UNSAVED = "尚未保存的设置：{} 项";
    INFO_LOG = "诊断记录：{} 个文件，共 {}。最近的事件（时间是 UTC）：";
    INFO_NO_LOG = "诊断记录：无法取得";
    INFO_ASK = "复制以下全部文字？";
    INFO_ASK_WHAT = "剪贴板会得到和下面完全相同的文字。";
    INFO_TEXT = "诊断信息全文";
    INFO_COPIED = "诊断信息已复制";
    INFO_NOT_COPIED = "没有复制：剪贴板正被其他程序使用，请再试一次";

    // Privacy.
    PRIVACY_NOTHING_SENT = "不送出任何数据";
    PRIVACY_NOTHING_SENT_WHAT = "系统监控不连接网络、不接受连接、不检查更新，也不把 IP 地址查成名称。插件商店的列表和插件的更新，由 FinalTools 自己联网取得。";
    PRIVACY_WHERE = "数据放在哪里";
    PRIVACY_WHERE_WHAT = "全部在这台电脑上，文件夹是 {}（%LOCALAPPDATA% 是你的账号自己的位置）。只有目前的 Windows 账号可以读取；没有加密。用管理员身份的程序仍然可能取得它们。";
    /// When it is not certain who may read them.
    PRIVACY_WHERE_UNSURE = "全部在这台电脑上，文件夹是 {}（%LOCALAPPDATA% 是你的账号自己的位置）。没能确认只有目前的 Windows 账号可以读取：谁能读取由这个文件夹的权限决定，请检查。没有加密。用管理员身份的程序也可能取得它们。";
    PRIVACY_KINDS = "保存哪些数据";
    PRIVACY_SETTINGS = "设置：你在设置页选的值，以及上一份可用的设置（{}）。一直保留，“重置所有设置”会让它回到默认值。不含命令行、账号、电脑名称或 IP 地址。";
    PRIVACY_FRAME = "窗口状态：大小、位置、是否最大化和上次停留的页面（{}）。每次关闭时更新。";
    PRIVACY_LOG = "诊断记录：时间、事件种类和错误代码（{}）。合计不超过 10 MB，超过时先删最旧的；可以在设置页全部清除。";
    PRIVACY_KEPT = "保留的原件：无法辨认的设置，最多 3 份（{}）。可以在设置页全部清除。";
    PRIVACY_RUNNING = "运行标记：这次运行的进程编号和开始时间，以及打开它的 FinalTools 的进程编号和开始时间（{}），用来知道上次有没有正常结束。正常关闭时删除。";
    PRIVACY_DELETE = "怎么全部删除";
    PRIVACY_DELETE_WHAT = "关闭系统监控，再删除上面的文件夹。目前从 FinalTools 移除插件时，不会删除这个文件夹。";
    PRIVACY_CLIPBOARD = "复制与记录";
    PRIVACY_CLIPBOARD_WHAT = "一般复制不包含命令行和账号，其他文字里的账号名称、电脑名称和 IP 地址会换成代称。一般复制和历史记录不检查名称等文字里是否写了命令；刚好有时，会照原样保留。";

    // Before there is a window.
    TOO_OLD = "系统监控需要 Windows 11 24H2（组建 26100）或更新的版本。这台电脑是组建 {}，所以没有打开，也没有留下任何数据。";
    NO_PLACE = "Windows 没有给出存放数据的位置，所以没有打开。请重新登录 Windows 后再试。";
    OPEN_ALREADY = "系统监控已经打开，但没能让它的窗口来到前面。请从任务栏切换过去。";
    NO_WINDOW = "没能打开窗口，请更新显卡驱动后再试。已保存的设置没有改变。";
    NOT_X64 = "系统监控只支持 x64 的电脑，所以没有打开，也没有留下任何数据。";
}

/// Said only in the build for tests.
#[cfg(feature = "trial")]
pub mod trial {
    use super::Word;

    words! {
        TRIAL = "测试";
        TRIAL_SOURCE = "测试来源";
        TRIAL_COUNT = "第 {} 次读取";
        TRIAL_ADMINISTRATOR = "需要管理员身份";
        TRIAL_ADMINISTRATOR_WHAT = "这项测试数据需要管理员身份才能读取。插件版不提供提高权限，说明在“关于”页。";
        TRIAL_REFUSED = "被 Windows 拒绝";
        TRIAL_REFUSED_WHAT = "已经是管理员身份，但 Windows 仍然拒绝读取这项测试数据。";

        ALL_VALUES = "测试数据";
        ALL_READ = "{} 毫秒前读取";
        ALL_WHOLE = "整机";
        ALL_PROCESSOR = "处理器";
        ALL_PROCESSORS = "各逻辑处理器（%）";
        ALL_TOTAL = "内存总量";
        ALL_AVAILABLE = "可用内存";
        ALL_USED = "使用中的内存";
        ALL_COMMITTED = "已认可";
        ALL_LIMIT = "认可上限";
        ALL_BATTERY = "电池";
        ALL_DISKS = "磁盘和磁盘区";
        ALL_DISK = "磁盘";
        ALL_NETWORK = "网络";
        ALL_HARDWARE = "硬件接口";
        ALL_VIRTUAL = "虚拟接口（不计入合计）";
        ALL_SUM = "合计（接收、发送）";
        ALL_CARDS = "显卡";
        ALL_CARD = "显卡 {}";
        ALL_CHOSEN = "选取的进程";
        ALL_NONE = "没有选取进程";
        ALL_ENDED = "已结束";
        ALL_ID = "编号、建立时间、序号";
        ALL_NAME = "名称";
        ALL_TITLE = "窗口标题";
        ALL_PARENT = "父进程";
        ALL_PATH = "路径";
        ALL_COMMAND = "命令行";
        ALL_ACCOUNT = "账号";
        ALL_INTEGRITY = "完整性";
        ALL_CRITICAL = "系统关键进程";
        ALL_THREADS = "线程数";
        ALL_DESCRIPTION = "说明（未经验证）";
        ALL_COMPANY = "公司（未经验证）";
        ALL_VERSION = "版本（未经验证）";
        ALL_RATES = "处理器、专用工作集、读写、显卡";
        ALL_PROCESSES = "进程";
        ALL_COUNT = "共 {} 个";
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_are_put_in_order_and_missing_ones_leave_nothing() {
        assert_eq!(IS_NOW.with(&["外观", "深色"]), "外观，目前是深色");
        assert_eq!(IS_NOW.with(&["外观"]), "外观，目前是");
        assert_eq!(
            DEFAULT_IS.with(&["{}"]),
            "默认：{}",
            "a part is text, not a place"
        );
    }

    #[test]
    fn the_test_language_marks_both_ends_and_keeps_the_places() {
        let all = ALL.iter();
        #[cfg(feature = "trial")]
        let all = all.chain(trial::ALL);
        for word in all {
            let marked = pseudo(word.0);
            assert!(marked.starts_with('［') && marked.ends_with('］'));
            assert_eq!(marked.matches("{}").count(), word.0.matches("{}").count());
            let (long, short) = (marked.chars().count(), word.0.chars().count());
            assert!(long * 2 >= short * 3, "{marked}");
        }
    }

    /// Lines of the other files with a Chinese character in a string. Comments are English in this repository.
    #[test]
    fn all_words_are_here() {
        fn look(folder: &std::path::Path, found: &mut Vec<String>) {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    look(&path, found);
                } else if path.extension().is_some_and(|e| e == "rs")
                    && !path.ends_with("words.rs")
                    && !path.ends_with("tests.rs")
                {
                    let text = std::fs::read_to_string(&path)
                        .unwrap()
                        .replace("\r\n", "\n");
                    // What tests say is not seen by anybody.
                    let text = text.split("#[cfg(test)]\nmod tests").next().unwrap();
                    let wide = |l: &&str| l.chars().any(|c| ('\u{3000}'..='\u{ffef}').contains(&c));
                    found.extend(
                        text.lines()
                            .filter(wide)
                            .map(|l| format!("{}: {l}", path.display())),
                    );
                }
            }
        }
        let mut found = Vec::new();
        look(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut found,
        );
        assert!(found.is_empty(), "{found:#?}");
    }
}
