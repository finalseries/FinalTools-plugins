//! Every word a person can see or hear, in one place (SM-REQ-143, C10): a second language is a second column here. A test
//! looks through the other files for words that are not here.

use gpui::SharedString;

/// One text. `{}` stands for what [`Word::with`] is given, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Word(&'static str);

impl Word {
    /// The names of keys, which are the same in every language ([`crate::keys`]).
    pub(crate) const fn of_keys(text: &'static str) -> Word {
        Word(text)
    }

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
    /// Beside the mark, when the program would stay otherwise (SM-REQ-924).
    ADMINISTRATOR_ENDS = "关闭后会完全结束，不会留在后台。";
    PAGES = "页面";
    NOTICES = "提醒";

    // Buttons.
    CANCEL = "取消";
    DISMISS = "知道了";
    CLOSE = "关闭";
    MINIMIZE = "最小化";
    MAXIMIZE = "最大化";
    AS_BEFORE = "向下还原";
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
    LACK_UNUSED = "现在没有程序在用它，为了不妨碍它休眠，没有读取";
    LACK_NOT_PROVIDED = "这台电脑不提供";
    LACK_NOT_INSTALLED = "没有安装，可以在设置里安装";
    LACK_WITHHELD = "里面可能有密码，所以不读取别的账号和管理员程序的";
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
    /// The same where there is little room; all of it is said for the pointer and by a screen reader.
    MISSING_SHORT = "缺 {}";
    CARDS_MISSING = "有 {} 张显卡没有计入";
    NO_BATTERY = "没有检测到电池";
    NO_CARD = "没有检测到显卡";
    NO_NETWORK = "没有检测到已连接的网络接口";
    NO_DISK = "没有检测到磁盘";

    // The processes.
    OF_NAME = "名称";
    OF_PID = "进程编号";
    OF_PID_SHORT = "编号";
    OF_PROCESSOR = "处理器";
    OF_PRIVATE = "内存（专用工作集）";
    OF_CARDS = "显卡";
    OF_CARDS_WHAT = "最忙的一张显卡里，最忙的一个引擎用了多少。";
    OF_TRAFFIC = "网络";
    OF_TRAFFIC_WHAT = "上传加下载。用管理员身份读取时，按每次收发的字节数加总。没有管理员身份时由 Windows 的统计估算，可能偏低，经过 VPN 和只用 UDP 的程序不一定都算得到。";
    OF_VIDEO = "显存";
    OF_VIDEO_WHAT = "独立显卡上的专用显存。没有独立显卡时，是内置显卡使用的全部内存。";
    OF_ENGINE = "GPU 引擎";
    OF_ENGINE_WHAT = "用得最多的是哪一张显卡的哪一个引擎，例如 3D 或视频解码。";
    OF_CARD_0 = "GPU 0";
    OF_CARD_1 = "GPU 1";
    OF_CARD_2 = "GPU 2";
    OF_CARD_3 = "GPU 3";
    OF_BORROWED = "共享显存";
    OF_BORROWED_WHAT = "显卡向电脑借用的内存，所有显卡加在一起。";
    OF_CREATED = "建立时间";
    OF_PARENT = "父进程";
    OF_PATH = "路径";
    OF_ACCOUNT = "账号";
    OF_INTEGRITY = "完整性等级";
    OF_TITLE = "窗口标题";
    OF_THREADS = "线程数";
    OF_DESCRIPTION = "文件说明";
    OF_COMPANY = "公司";
    OF_CRITICAL = "系统关键进程";
    OF_COMMAND = "命令行";
    INTEGRITY_UNTRUSTED = "不受信任";
    INTEGRITY_LOW = "低";
    INTEGRITY_MEDIUM = "中";
    INTEGRITY_HIGH = "高";
    INTEGRITY_SYSTEM = "系统";
    INTEGRITY_PROTECTED = "受保护";
    READING_WHY = "读取中：正在等待数据";
    ENDED = "已结束";
    NOT_OF_GROUPS = "不适用";
    /// Behind a name.
    NUMBER_IS = "（{}）";
    BESIDE = "（{}）";
    MEMBERS = "{} 个进程";
    HIGHEST = "最高 ";
    /// A card by its number, as Windows' own task manager has it.
    CARD_NUMBER = "GPU {}";
    SPACED = " {}";
    ON_CARD = "{} · {}";
    ENGINE_DRAW = "3D";
    ENGINE_COPY = "复制";
    ENGINE_ENCODE = "视频编码";
    ENGINE_DECODE = "视频解码";
    ENGINE_OTHER = "其他";
    ENGINE_NONE = "没有使用";
    /// In the clipboard, for what is the person's own.
    INSTEAD_COMPUTER = "<电脑名称>";
    INSTEAD_ACCOUNT = "<账号名称>";
    INSTEAD_ADDRESS = "<IP 地址>";
    INSTEAD_FOLDER = "<用户文件夹>";

    // The page of processes.
    PROCESSES = "进程";
    SEARCH = "搜索名称、路径、窗口标题、文件说明、公司，或完整的进程编号；最多 256 个字";
    SEARCH_LENGTH = "{}/256";
    SEARCH_CLEAR = "清除搜索";
    SEARCH_COMMANDS = "同时搜索命令行";
    SEARCH_TOO_LONG = "没有套用：搜索文字最多 256 个字，这次会有 {} 个。原来的文字没有改变。";
    SEARCH_LINE_END = "粘贴的文字结尾有一个换行，已经去掉。";
    COUNT_ALL = "共 {} 个进程";
    COUNT_FOUND = "符合 {} 个，共 {} 个进程";
    NONE_FOUND = "没有符合搜索的进程";
    OPEN_ALL = "全部展开";
    CLOSE_ALL = "全部收合";
    OPEN = "展开";
    CLOSE_UP = "收合";
    CHOOSE_COLUMNS = "栏位…";
    PAUSE = "暂停更新";
    GO_ON = "继续更新";
    PAUSED = "已暂停，数据时间 {}";
    GROUPS_WHAT = "分组只看路径是否相同，不代表已确认来源";
    /// Behind a number.
    OUT_OF = "/ {}";
    UNIT_OUT_OF = "{} / {}";
    CARD_BUILT_IN = "内显";
    CARD_SEPARATE = "独显";
    CARD_HAS = "显存 {} / {}";
    TILE_WHAT = "按下后，{}用得最多的排在最前面";
    MORE = "更多";
    LOOK = "看它的详细资料";
    LOOK_NOT = "收起详细资料";
    LOOK_IN_GROUP = "分组里用处理器最多的是 {}，显示的是它的资料";
    TITLE_WHAT = "前面是文件自己写的说明，没有经过验证；后面是文件的名称。";
    END_SHORT = "结束";
    STARTUP_SEARCH_SHORT = "搜索启动项";
    SERVICES_SEARCH_SHORT = "搜索服务";
    LINKS_SEARCH_SHORT = "搜索连接";
    SEARCH_SHORT = "搜索程序";
    NUMBERS_WHAT = "这些数字怎么算的";
    COLUMNS_USUAL = "常用";
    COLUMNS_CARDS = "显卡";
    COLUMNS_MORE = "更多";
    COLUMNS_BACK = "恢复默认栏位和栏宽";
    COLUMN_ABOUT = "大约";
    REFUSED = "有 {} 个进程的部分数据需要管理员身份";
    REFUSED_WHY = "为什么";
    IS_CHOSEN = "已选取：{}";
    MISSING_WHY = "缺值原因：{}";
    SORTED_FALLING = "{}，目前依这一栏由大到小";
    SORTED_RISING = "{}，目前依这一栏由小到大";
    FOUND_BY_COMMAND = "命令行符合";
    FOUND_BELOW = "本身不符合";
    FOUND_MEMBERS = "{} 个符合，合计含全部成员";
    LEVEL_IS = "第 {} 层";
    NOW_AT = "现在第 {} 行，共 {} 行";
    AND = "，";
    /// A column and what is in it, as they are said.
    IS = "{}：{}";
    NOT_CHOSEN_UNSURE = "不能选取：读不到这个进程的建立时间，无法确认它是哪一个";
    NOT_CHOSEN_ENDED = "不能选取：这个进程已经结束";
    NOT_CHOSEN_UNSEEN = "不能选取：它已经不符合搜索";
    NOTHING_CHOSEN = "还没有选取进程";
    LOST_ENDED = "选取的进程已结束：{}";
    LOST_UNSURE = "无法再确认选取的进程，已取消选取：{}";
    FILTERED_BY = "{}；筛选：{}";
    LOST_UNSEEN = "选取的项目不符合搜索，已取消选取：{}";
    LOST_UNGROUPED = "选取的分组已不再显示，已取消选取：{}";

    MENU = "操作";
    DETAILS = "详细资料";
    COPY_ROW = "复制这一行";
    COPY_CELL = "复制“{}”";
    COPIED = "已复制";
    COPIED_REPLACED = "，其中 {} 处换成了代称";
    COPIED_WITHOUT = "，没有复制这些栏位：{}";
    NOT_COPIED = "没有复制：剪贴板正被其他程序使用，请再试一次";
    NOT_COPIED_NAMES = "没有复制：无法取得这台电脑和账号的名称，不能确认内容里有没有它们";
    NOT_COPIED_PRIVATE = "没有复制：“{}”可能含有个人信息，一般复制不包含它";
    NOT_COPIED_COMMAND = "没有复制：命令行可能含有密码。需要时，请使用详细资料里的“复制命令行”";
    COPY_FIELD = "复制这一项";
    COPY_COMMAND = "复制命令行";
    COPY_COMMAND_NOT = "不能复制命令行：{}";
    COPY_COMMAND_NOTHING = "内容是空白";
    COMMAND_COPIED = "命令行已复制，可能含有密码，请留意粘贴的位置。它不会进入剪贴板历史记录，也不会同步到其他设备";
    COPY_COMMAND_ASK = "复制 {} 的命令行？";
    COPY_COMMAND_MARKS = "内容含有 {} 个换行或其他看不见的字符。粘贴到命令窗口时，可能立刻执行，或看起来和实际不同。";
    COPY_COMMAND_ZERO = "其中有 U+0000，剪贴板遇到它就会中断，所以不能复制原始内容。";
    COPY_COMMAND_CUT = "命令行已截短，只能复制保留下来的部分。";
    COPY_MARKED = "复制加上记号的文字";
    COPY_ORIGINAL = "复制原始内容";
    COPY_KEPT = "复制保留的部分";

    NOT_RUNNING = "没有执行";
    NO_PROCESS = "没有所属进程";
    UNSURE_PROCESS = "无法确认进程";
    OF_HOST = "进程名称";
    RAW_VALUE = "原始数值 {}";
    DOUBT_CHANGING = "无法确认进程：服务的状态正在改变，Windows 这时不保证进程编号有效";
    DOUBT_GONE = "无法确认进程：没有使用这个编号的进程，原本的进程可能已经结束";
    DOUBT_LATER = "无法确认进程：现在使用这个编号的进程，比这个连接项目更晚开始";
    DOUBT_ANOTHER = "无法确认进程：原本的进程已经结束，这个编号换给了别的进程";
    DOUBT_UNREAD = "无法确认进程：读不到进程或连接项目的开始时间";

    SERVICES = "服务";
    SERVICES_SEARCH = "搜索名称、说明、执行文件路径、进程名称或进程编号；最多 256 个字";
    SERVICES_COUNT = "共 {} 个服务";
    SERVICES_FOUND = "符合 {} 个，共 {} 个服务";
    SERVICES_NONE = "Windows 没有回报任何服务";
    SERVICES_NONE_READ = "没有读到任何服务，原因在下面";
    SERVICES_NONE_FOUND = "没有符合条件的服务";
    SEARCH_AND_FILTER_CLEAR = "清除搜索和筛选";
    SERVICES_WHAT = "这里列出 Windows 的服务。不包含驱动程序，也不包含每位用户的服务所用的模板。目前账号没有权限查询的服务，Windows 会直接略过而不告知，所以清单可能不完整。要改启动类型，可以使用 Windows 的“服务”工具；系统监控不会代为打开它。";
    SERVICES_LACK = "服务清单{}";
    SERVICE_CONFIGS_LACK = "启动类型、说明、命令行和账号{}";
    SERVICES_REFUSED = "有 {} 个服务的部分内容被 Windows 拒绝，管理员才看得到。";
    SERVICE_DISPLAY = "显示名称";
    SERVICE_NAME = "服务名称";
    SERVICE_STATE = "状态";
    SERVICE_START = "启动类型";
    SERVICE_TRIGGER = "触发条件";
    SERVICE_ABOUT = "说明";
    SERVICE_COMMAND = "服务命令行";
    SERVICE_ACCOUNT = "执行账号";
    SERVICE_KIND = "执行方式";
    NO_DISPLAY = "没有显示名称，这是服务名称";
    SERVICE_RUNNING = "执行中";
    SERVICE_STOPPED = "已停止";
    SERVICE_STARTING = "正在启动";
    SERVICE_STOPPING = "正在停止";
    SERVICE_RESUMING = "正在继续";
    SERVICE_PAUSING = "正在暂停";
    SERVICE_PAUSED = "已暂停";
    START_AUTOMATIC = "自动";
    START_LATE = "自动（延迟启动）";
    START_MANUAL = "手动";
    START_DISABLED = "停用";
    HAS_TRIGGER = "有触发条件";
    HAS_NO_TRIGGER = "没有";
    TRIGGER_WHAT = "有触发条件的服务，可能不依启动类型执行。";
    KIND_OWN = "由独立进程执行";
    KIND_SHARED = "由共用进程执行";
    KIND_EITHER = "登记为独立和共用进程都可以";
    SERVICE_GONE = "已移除";
    SERVICE_LOST = "选取的服务已移除：{}";
    SERVICE_NOT_CHOSEN = "不能选取：这个服务已移除";
    SERVICE_NOTHING_CHOSEN = "还没有选取服务";
    SERVICES_ALL = "全部";
    SERVICES_ONLY_RUNNING = "执行中";
    SERVICES_ONLY_STOPPED = "已停止";
    SERVICES_ONLY = "看哪些服务";
    SERVICES_HEADLINE = "{} 个服务正在执行";
    SERVICES_REMARK = "只能查看。在设置里打开管理员后，可以启动和停止。";
    SERVICES_ASKS = "启动或停止服务时，Windows 会再问你一次。";
    SERVICE_STOP = "停止";
    SERVICE_START_IT = "启动";
    SERVICE_STOPS = "正在停止 {}，请在 Windows 的窗口里确认";
    SERVICE_STARTS = "正在启动 {}，请在 Windows 的窗口里确认";
    SERVICE_IS_STOPPED = "已停止 {}";
    SERVICE_IS_STARTED = "已启动 {}";
    SERVICE_UNSAID = "不能确认 {} 有没有照做：执行的程序没有回报结果。请看清单里的状态。";
    SERVICE_ENDED = "{} 启动后自己停止了。有些服务没有事情可做时会这样";
    SERVICE_AT_IT = "{} 还没有完成，请看清单里的状态";
    SERVICE_NOT_STOPPED = "没有停止 {}：{}";
    SERVICE_NOT_STARTED = "没有启动 {}：{}";
    SERVICE_NEEDED_BY = "正在运行的 {} 需要它。要先停止那些服务";
    SERVICE_NEEDED_BY_MORE = "正在运行的 {} 等 {} 个服务需要它。要先停止那些服务";
    SERVICE_NEEDED_BY_SOME = "正在运行的其他服务需要它";
    SERVICE_STAYS = "它现在不接受停止";
    SERVICE_SILENT = "它没有及时回应 Windows";
    SERVICE_DISABLED = "它的启动类型是“已禁用”，Windows 不会启动它";
    SERVICE_NO_LONGER = "已经没有这个服务";
    SERVICE_NEEDS_OTHER = "它需要的另一个服务没有启动";
    SERVICE_CHANGES = "它正在改变状态";
    SERVICE_OWN = "系统监控正在用它读取数据";
    /// Of whatever is done once for an administrator.
    ACT_NEEDS_READER = "要先在设置里打开“用管理员身份读取”";
    ACT_ASKS = "正在处理 {}，请在 Windows 的窗口里确认";
    ACT_CHANGED = "它已经和画面显示的不同，请看过更新后的内容再操作";
    ACT_NO_READER = "读取服务不在这台电脑上，请在设置里重新打开“用管理员身份读取”";
    ACT_DENIED = "Windows 连管理员也不允许";
    ACT_FAILED = "Windows 没有完成，错误编号 {}";
    NOT_COPIED_SERVICE = "没有复制：“{}”可能含有密码或个人信息，系统监控不提供复制它的方式";
    GO_TO_PROCESS = "前往进程";
    GO_TO_PROCESS_NOT = "不能前往进程：{}";
    GOING_TO_PROCESS = "正在核对进程…";
    PROCESS_NOT_ITS = "没有前往进程：它已经不在原本显示的那个进程里，请看更新后的清单";
    PROCESS_NOT_SAME = "没有前往进程：它已经结束，或编号换给了别的进程";
    PROCESS_NOT_SURE = "没有前往进程：无法确认现在是不是同一个进程";
    PROCESS_NOT_LISTED = "没有选取进程：进程页已暂停，暂停时的清单里没有它。继续更新后再试一次";
    PROCESS_NOT_THERE = "没有选取进程：清单里没有它";
    SERVICE_NOT_LISTED = "没有选取服务：服务页已暂停，暂停时的清单里没有它。继续更新后再试一次";
    SERVICE_NOT_THERE = "没有选取服务：它已移除";
    SERVICES_OF = "{} 个服务";
    SERVICES_OF_PROCESS = "这个进程正在执行的服务";
    SERVICES_OF_NONE = "Windows 没有回报这个进程在执行任何服务";
    SERVICES_OF_MORE = "{}，还有 {} 个。按 Enter 在详细资料里看全部";
    SERVICES_OF_LIST = "服务：{}";
    SERVICES_OF_LACK = "服务标示{}";
    SERVICE_GO = "按 Enter 或“前往服务”，在服务页查看它";
    GO_TO_SERVICE = "前往服务";
    GO_TO_SERVICE_NOT = "没有选取服务：服务清单{}";
    GO_TO_SERVICE_GONE = "没有前往服务：选取的服务已经不在这个进程里，请先选取另一个";
    NOT_COPIED_SERVICE_GONE = "没有复制：选取的服务已经不在这个进程里，请先选取另一个";
    SERVICE_NTH = "服务 {}";
    SERVICE_NAME_IS = "，服务名称 ";
    SERVICE_STATE_IS = "，{}";
    NO_SERVICES = "没有";

    LINKS = "连接";
    LINKS_SEARCH = "搜索进程名称或 IP 地址，数字也比对进程编号和端口；最多 256 个字";
    LINKS_COUNT = "共 {} 个连接项目";
    LINKS_FOUND = "符合 {} 个，共 {} 个连接项目";
    LINKS_NONE = "目前没有连接项目";
    LINKS_NONE_READ = "没有读到任何连接项目，原因在下面";
    LINKS_NONE_FOUND = "没有符合条件的连接项目";
    LINKS_WHAT = "清单是每次更新当下的内容，存在时间比更新间隔短的连接可能不会出现。不包含虚拟机、容器等有自己网络的环境里面的连接。清单不代表连接是否安全。";
    LINKS_ALL = "全部";
    LINKS_ONLY_TCP = "TCP";
    LINKS_ONLY_UDP = "UDP";
    LINKS_ONLY_LISTENING = "监听";
    LINKS_ONLY_CONNECTED = "已连接";
    LINKS_ONLY = "看哪些连接";
    LINKS_HEADLINE = "{} 个程序在用网络";
    LINKS_REMARK = "只显示谁连到哪里，不代表安全或不安全。";
    LINKS_JOINED = "{} 个连接";
    LINKS_JOINED_SPEED = "{} 个连接　↓ {}　↑ {}";
    LINK_PROTOCOL = "协议";
    LINK_LOCAL = "本机地址和端口";
    LINK_REMOTE = "远程地址和端口";
    LINK_STATE = "状态";
    LINK_RECEIVED = "下载";
    LINK_SENT = "上传";
    LINK_SPEED = "下载和上传合计";
    LINKS_BY = "怎样归类";
    LINKS_BY_PROGRAM = "按程序";
    LINKS_BY_ADDRESS = "按地址";
    LINKS_SPEED = "↓ {}　↑ {}";
    LINKS_PROGRAMS = "{} 个程序，用得最多的在最前面。";
    LINKS_ADDRESSES = "{} 个地址，用得最多的在最前面。";
    LINKS_ADDRESSES_HEADLINE = "连到 {} 个地址";
    LINKS_SHORT = "有一部分没有来得及记下，实际的网速比这里高。";
    LINK_WAITS = "在端口 {} 等待";
    LINK_AT_PORT = "端口 {}";
    LINK_LOCAL_ADDRESS = "本机地址";
    LINK_LOCAL_PORT = "本机端口";
    LINK_REACH = "接受范围";
    LINK_REMOTE_ADDRESS = "远程地址";
    LINK_REMOTE_PORT = "远程端口";
    LINK_CREATED = "开始时间";
    LINK_SERVICES = "这个进程的服务";
    LINK_OWNER = "进程对应";
    LINK_NAME = "{} {}";
    LINK_NAME_BOTH = "{} {} 到 {}";
    LINK_TIMES = "{} 笔相同";
    LINK_GONE = "已不在清单中";
    LINK_LOST = "选取的连接项目已不在清单中：{}";
    LINK_NOT_CHOSEN = "不能选取：这个连接项目已不在清单中";
    LINK_NOTHING_CHOSEN = "还没有选取连接项目";
    REACH_ALL = "所有接口";
    REACH_OWN = "只限本机";
    REACH_ONE = "特定地址";
    REACH_WHAT = "这不代表防火墙允许从外面连进来。";
    OWNER_BY_TIME = "依时间先后推定";
    OWNER_WHAT = "系统时间曾经往回调整，而且编号已换给别的进程时，可能标到错误的进程。";
    LINK_OF_SEVERAL = "这个进程执行两个以上的服务，无法得知是哪一个服务使用这个连接。";
    TCP_CLOSED = "已关闭";
    TCP_LISTEN = "监听";
    TCP_SYN_SENT = "正在连接";
    TCP_SYN_RECEIVED = "收到连接请求";
    TCP_ESTABLISHED = "已连接";
    TCP_FIN_WAIT_1 = "正在关闭（等待对方确认）";
    TCP_FIN_WAIT_2 = "正在关闭（等待对方关闭）";
    TCP_CLOSE_WAIT = "对方已关闭，等待本机程序关闭";
    TCP_CLOSING = "双方同时关闭";
    TCP_LAST_ACK = "等待最后确认";
    TCP_TIME_WAIT = "等待超时";
    TCP_DELETE = "正在删除";
    COPY_REMOTE = "复制远程地址";
    COPY_REMOTE_NOT = "不能复制远程地址：{}";
    COPIED_REMOTE = "已复制远程地址";
    NOT_COPIED_LOCAL = "没有复制：本机地址不能单独复制";
    NOT_COPIED_REMOTE = "没有复制：一般复制不包含 IP 地址。需要时，请使用详细资料里的“复制远程地址”";
    NOT_COPIED_NO_REMOTE = "没有复制：这个连接项目没有远程地址";

    CLAIMED = "文件自己宣称，未经验证";
    /// What became of something that is looked at closer, and when that was found.
    GONE_SINCE = "{}（{} 发现）";
    HAS_ENDED = "已结束（{} 发现）";
    IS_UNSURE = "无法确认是不是同一个进程，已停止更新（{} 发现）";
    GO_TO_PARENT = "前往父进程";
    GO_TO_PARENT_NOT = "不能前往父进程：{}";
    PARENT_NOT_THERE = "更新已暂停，列表里没有这个父进程，所以没有选取任何进程";
    OPEN_PLACE = "打开文件位置";
    OPEN_PLACE_NOT = "不能打开文件位置：{}";
    OPEN_PLACE_ADMINISTRATOR = "系统监控正以管理员身份运行，无法用一般权限打开文件夹，所以没有打开";
    OPEN_PLACE_GONE = "文件已经不在原来的位置，所以没有打开";
    OPEN_PLACE_FAILED = "没能打开文件位置";
    OPEN_PLACE_ODD = "这个路径不能交给文件资源管理器";

    // Ending processes.
    END_PROCESS = "结束进程";
    END_GROUP = "结束分组";
    END_TREE = "结束进程树";
    END_WHAT = "会立即强制结束。没有保存的数据会丢失，而且无法恢复。";
    END_ASK = "{}？";
    END_ASK_MANY = "{}？共 {} 个进程";
    END_CONFIRM = "结束 {} 个进程";
    END_LIST = "要结束的进程";
    END_ALL_ENDED = "这些进程都已经结束，没有可以结束的了";
    END_LOOKING = "正在重新读取要结束的进程…";
    END_BUSY = "前一次操作还没有结果，请等它完成";
    END_CLOSING = "窗口正在关闭";
    END_ALONE = "这个进程没有下层进程";
    END_NO_NUMBERS = "这个 Windows 版本无法可靠地确认父子关系；“结束进程”和“结束分组”照常可用";
    END_NO_NUMBER = "无法确认这个进程和其他进程的父子关系";
    END_OF_GROUP = "选取的是分组，不是一个进程";
    END_NOT = "不能{}：{}";
    END_ASKED_OTHER = "没有结束任何进程：另一个确认框已经打开，请先处理它，再重新操作。";
    END_CREATED = "，建立于 ";
    END_PATH = "路径：";
    END_LEVEL = "，第 {} 层";
    END_TAG_ENDED = "，已结束";
    END_TAG_OTHER = "，其他用户的进程";
    END_TAG_SYSTEM = "，Windows 服务账号的进程";
    END_TAG_BEYOND = "，要管理员身份";
    END_BELOW_ONE = "它有 {} 个下层进程，不会一起结束。";
    END_BELOW = "另有 {} 个下层进程不在清单里，不会一起结束。";
    END_HIDDEN = "其中 {} 个因为搜索或收合，没有显示在进程页。";
    END_CERTAIN = "只包含能确认父子关系的进程。";
    END_STILL = "另有 {} 个先前已经要求结束、仍在等待停止，没有列入。";
    END_OTHER = "其中 {} 个由另一个用户账号运行，结束后会影响那位用户；清单里已经标出。";
    END_SYSTEM = "其中 {} 个由 Windows 的服务账号运行，结束后可能使某个系统功能或服务停止；清单里已经标出。";
    END_BEYOND = "其中 {} 个要用管理员身份结束。确认之后，Windows 会再问你一次。";

    // Why one is not ended.
    KEPT_CRITICAL = "它是系统关键进程，结束后整台电脑可能立即死机";
    KEPT_KERNEL = "它是 Windows 核心的进程，不是一般程序，不能安全结束";
    KEPT_SESSION = "它是登录会话的系统进程，结束后可能立即登出，或使桌面停止工作";
    KEPT_OWN = "它是系统监控自己，结束后无法回报结果";
    KEPT_HOST = "它是启动系统监控的 FinalTools，结束后系统监控会一起关闭";
    KEPT_UNSURE = "无法确认它是否受保护（{}）";
    KEPT_UNKNOWN = "无法确认它是哪一个进程";
    KEPT_UNKNOWN_WHY = "无法确认它是不是清单里的那一个（{}）";
    NOT_ENDED = "没有结束 {}：{}。";
    NOT_ENDED_MANY = "没有结束任何进程：其中有 {} 个受保护或无法确认。可以改为逐一结束其他进程。";
    NOT_ENDED_GONE = "没有打开确认框：选取的进程或分组已经结束。";
    NOT_ENDED_UNREAD = "没有结束任何进程：无法重新读取进程（{}）。";
    NOT_ENDED_STILL = "没有打开确认框：已经要求结束，仍在等待停止。";
    NOT_ENDED_ALONE = "没有打开确认框：这个进程已经没有下层进程。";
    /// Without an administrator's rights.
    MAY_BE_REFUSED = "在设置里打开“用管理员身份读取”后也许可以，但仍可能被拒绝；说明在“关于”页。";
    /// With them, when what the service reads has not come yet.
    MAY_BE_LATE = "管理员读取已经打开，可能还没有读到它，请稍后再试一次。";
    REFUSED_ALWAYS = "已经是管理员身份，但 Windows 仍然拒绝。";

    // What came of it.
    END_IS = "{}：{}。";
    END_IS_WHY = "{}：{}，{}。";
    END_COUNT = "{} {} 个";
    END_ENDED = "已结束";
    END_BEFORE = "原本就已结束";
    END_GONE = "已经不在了";
    END_REFUSED = "被 Windows 拒绝";
    END_NOT_YET = "尚未完成";
    END_NOT_DONE = "没有执行";
    END_UNSAID = "结果不明";
    END_UNSAID_WHY = "以管理员身份结束的程序没有回报结果，请看清单里它是否还在";
    END_NOT_YET_WHY = "可能在等待设备或其他工作，停止后会自动更新";
    END_OTHERS = "因为其他目标没有结束";
    END_CLOSED = "窗口正在关闭";
    END_NOT_RUN = "以管理员身份结束的程序没有运行";
    END_NOTHING = "没有可以结束的进程，原本的目标都已经结束。";
    END_LASTS = "已经结束的无法恢复。";
    END_NEW = "确认框打开后又看到 {} 个新的相关进程，没有包含在内；要结束它们，请重新操作。";
    END_EACH = "查看每一个";
    END_RESULTS = "每一个进程的结果";
    TO_ABOUT = "前往说明";
    EARLIER = "先前要求结束的 {} 仍未停止。";
    EARLIER_MANY = "先前要求结束的进程里，还有 {} 个仍未停止。";
    EARLIER_DONE = "先前要求结束、尚未停止的进程，现在都已经结束。";

    COLUMNS_CHOOSE = "选择栏位和栏宽";
    COLUMNS_CHOOSE_WHAT = "停在一栏上时，按左右方向键可以改变它的宽度；也可以用鼠标拖动列表里标题的右边缘。";
    COLUMN_WIDTH = "{}，宽 {}";
    COLUMN_FIXED = "这一栏一直显示，只能改变宽度。";

    // What is started when the person signs in.
    STARTUP = "启动项";
    STARTUP_SEARCH = "搜索名称、执行文件路径、文件说明或公司；最多 256 个字";
    STARTUP_STATE = "状态";
    STARTUP_SCOPE = "范围";
    STARTUP_SOURCE = "来源";
    STARTUP_PATH = "执行文件路径";
    STARTUP_COMMAND = "启动命令";
    STARTUP_PLACE = "来源位置";
    STARTUP_SINCE = "停用时间";
    STATE_ON = "启用";
    STATE_OFF = "停用";
    STATE_MANAGED = "由组织管理";
    SCOPE_USER = "目前用户";
    SCOPE_MACHINE = "全机";
    SOURCE_RUN = "注册表";
    SOURCE_RUN_32 = "注册表（32 位）";
    SOURCE_FOLDER = "启动文件夹";
    SOURCE_FOLDER_ALL = "共用启动文件夹";
    SOURCE_PACKAGE = "应用包";
    /// Whose it is, and what it is.
    PLACE_IS = "{}，{}";
    PLACE_PACKAGE = "由应用自己的包声明";
    COMMAND_OF_PACKAGE = "由应用自己的包声明，没有启动命令";
    COMMAND_NONE = "没有可以显示的启动命令";
    SINCE_NONE = "没有停用";
    SINCE_OTHER = "不是由系统监控停用，没有记录";
    BY_US = "由系统监控停用";
    STARTUP_BAD = "不是有效的启动命令";
    STARTUP_DAMAGED = "快捷方式无法辨认";
    STARTUP_MISSING = "找不到文件";
    STARTUP_PASSED = "不会执行";
    BAD_NOT_TEXT = "它的内容不是文字，不是有效的启动命令。";
    BAD_EMPTY = "它的内容是空的，不是有效的启动命令。";
    BAD_NO_NAME = "它没有名称，不是有效的启动命令。";
    DAMAGED_WHAT = "无法辨认这个快捷方式的内容，所以不知道它会执行什么。";
    MISSING_WHAT = "找不到它要执行的文件。仍然可以停用或启用。";
    LONG_WHAT = "启动命令超过 260 个字，超过了 Windows 说明文件所写的上限，所以可能不会执行。";
    PASSED_WHAT = "组织的原则让 Windows 略过这个来源，即使状态是启用也不会执行。";
    STARTUP_WHAT = "这里列出登录 Windows 时自动执行的程序。不包含计划任务、系统服务、只执行一次的项目（RunOnce）、由组织原则指定的程序，以及其他账号的启动项，所以清单以外仍可能有程序在登录时执行。";
    STARTUP_COUNT = "共 {} 个启动项";
    STARTUP_FOUND = "符合 {} 个，共 {} 个启动项";
    STARTUP_HEADLINE = "登录时会启动 {} 个程序";
    /// Not all places could be read, or of some it is not known whether they are started.
    STARTUP_HEADLINE_LEAST = "登录时至少会启动 {} 个程序";
    STARTUP_REMARK = "停用的下次登录就不会启动，程序本身还在。";
    STARTUP_REMARK_ALL = "停用的下次登录就不会启动，程序本身还在。改所有用户的启动项时，Windows 会再问你一次。";
    STARTUP_NONE = "这些来源里没有启动项";
    STARTUP_NONE_READ = "没有读到任何启动项，原因在下面";
    STARTUP_NONE_FOUND = "没有符合搜索的启动项";
    STARTUP_STILL_READING = "还在读取：{}";
    STARTUP_LOST_GONE = "选取的启动项已不在清单里：{}";
    STARTUP_NOT_CHOSEN = "不能选取：这个启动项已不在清单里";
    STARTUP_NOTHING_CHOSEN = "还没有选取启动项";
    STARTUP_GONE = "已不在清单里";
    STARTUP_SETTINGS = "前往 Windows 启动设置";
    STARTUP_SETTINGS_FAILED = "没能打开 Windows 设置。请从开始菜单打开“设置”，再选“应用”里的“启动”";
    STARTUP_SETTINGS_ADMINISTRATOR = "系统监控正以管理员身份运行，无法用一般权限打开 Windows 设置，所以没有打开。请从开始菜单打开“设置”，再选“应用”里的“启动”";
    NOT_COPIED_STARTUP = "没有复制：启动命令可能含有密码，系统监控不提供复制它的方式";

    SWITCH_OFF = "停用";
    SWITCH_ON = "启用";
    SWITCH_NOT_OFF = "不能停用：{}";
    SWITCH_NOT_ON = "不能启用：{}";
    SWITCHING = "正在处理：{}";
    SWITCH_BUSY = "前一次操作还没有结果，请等它完成";
    LOCKED_MACHINE = "它影响这台电脑的所有账号。在设置里打开“用管理员身份读取”后可以改，也可以到 Windows 启动设置里改";
    LOCKED_PACKAGE = "应用包的启动项只能在 Windows 启动设置里改";
    LOCKED_BAD = "它不是有效的启动命令，系统监控不修改它";
    LOCKED_NAME = "它的名称里有 U+0000，不能保证只改到这一个";
    LOCKED_UNSURE = "Windows 为它保存的启用状态，系统监控不认得，所以不修改。请到 Windows 启动设置里查看";
    LOCKED_UNAVAILABLE = "读不到它目前的启用状态";
    LOCKED_NOT_READ = "无法核对它目前的内容（{}），所以不修改。请到 Windows 启动设置里改";
    LOCKED_RECORDS = "停用记录现在读不到或无法辨认，不能记下是由系统监控停用的";
    LOCKED_CUT = "停用之后它的内容可能变了，而启动命令太长，看不到全文。请到 Windows 启动设置里启用";
    LOCKED_NO_COMMAND = "停用之后它的内容可能变了，而系统监控读不出它的启动命令。请到 Windows 启动设置里启用";
    SWITCH_ASK = "启用“{}”？";
    SWITCH_ASK_CHANGED = "停用之后，它的内容已经和当时不同。请先看目前的启动命令，再决定是否仍要启用。";
    SWITCH_ASK_UNKNOWN = "停用记录读不到、无法辨认，或有不认得的部分，所以无法核对停用之后它的内容有没有改变。启用之后，Windows 为它保存的内容也可能和停用之前不同。请先看目前的启动命令，再决定是否仍要启用。";
    SWITCH_ASK_COMMAND = "目前的启动命令";

    SWITCHED_OFF = "已停用 {}。之后登录时，Windows 不再执行它；目前正在执行的程序不受影响。";
    SWITCHED_ON = "已启用 {}。下次登录时才会执行，现在不会启动它。";
    SWITCHED_ON_DOUBTFUL = "已启用 {}，启用状态已经改变。{}";
    SWITCH_UNCHANGED = "没有改变 {}：{}。";
    SWITCH_WHY_LONG = "它的名称太长，不能交给管理员程序处理；可以在 Windows 的启动设置里切换";
    SWITCH_UNSURE = "无法确认 {} 目前的状态：{}。请看清单或 Windows 启动设置里的状态。";
    SWITCH_WHY_BUSY = "另一个修改正在进行，等了 5 秒仍未结束";
    SWITCH_WHY_GONE = "它已经不存在";
    SWITCH_WHY_OTHER = "它的内容已经和画面显示的不同，请看过更新后的内容再操作";
    SWITCH_WHY_SWITCHED = "它的启用状态已经被其他程序改变";
    SWITCH_WHY_NOT_READ = "无法核对它目前的内容，{}";
    SWITCH_WHY_RECORDS = "停用记录读不到或无法辨认，所以没有停用";
    SWITCH_WHY_NOT_SAVED = "停用记录无法保存（{}），所以没有停用";
    SWITCH_WHY_ASK = "启用前需要先确认，请再操作一次";
    SWITCH_WHY_DENIED = "Windows 拒绝修改";
    SWITCH_WHY_REFUSED = "Windows 没有完成修改（错误 {}）";
    SWITCH_WHY_NOT_ON_DISK = "Windows 没有确认启用状态已经写到磁盘，断电后可能是另一个状态";
    SWITCH_WHY_NOT_TAKEN = "重新读取后，启用状态不是预期的样子";

    RECORDS_BUSY = "暂时读不到停用记录，会自动再试。现在无法得知哪些是由系统监控停用的，也不能停用；仍然可以启用，但每次都会先询问。";
    RECORDS_BROKEN = "无法辨认停用记录，原来的内容不会改变。现在无法得知哪些是由系统监控停用的，也不能停用；仍然可以启用，但每次都会先询问。";
    RECORDS_UNKNOWN = "停用记录里有这个版本不认得的部分，会照原样保留；启用没有标示的停用项目时会先询问。";
    RECORDS_BEGIN = "保留原件并重新开始记录";
    RECORDS_BEGUN = "已重新开始记录，可以停用了。原件保留在 {}";
    RECORDS_READABLE = "停用记录现在读得到，没有重新开始";
    RECORDS_NOT_KEPT = "没有重新开始记录：无法另外保留原件。{}。原件没有改变。";
    RECORDS_NOT_SAVED = "没有重新开始记录：新的记录无法保存。{}。原件没有改变。";
    RECORDS_KEPT = "停用记录的原件";
    RECORDS_KEPT_WHAT = "停用记录无法辨认而重新开始时，会先另外保留那一份原件，最多 3 份。";
    RECORDS_KEPT_CLEAR = "清除停用记录的原件";
    RECORDS_KEPT_CLEAR_ASK = "清除停用记录的所有原件？";
    RECORDS_KEPT_CLEAR_WHAT = "会删除 {} 份停用记录的原件，无法复原。目前的停用记录和所有启动项都不变。";
    RECORDS_KEPT_CLEARED = "停用记录的原件已清除";

    // The page of the computer as a whole.
    PERFORMANCE = "效能";
    PROCESSOR = "处理器";
    MEMORY = "内存";
    DISK = "磁盘";
    NETWORK = "网络";
    CARD = "显卡";
    BATTERY = "电池";
    NETWORK_TOTAL = "网络合计";
    ITEMS = "项目";
    VIRTUAL_COUNT = "虚拟接口（{}）";
    DEVICE_GONE = "已移除或已中断";
    DEVICE_GONE_SAID = "已移除或已中断：{}";
    NO_HARDWARE = "没有已连接的硬件接口";
    LESS_THAN = "小于 {}";
    BOTH_RATES = "{}（{}）";
    WITH_SHARE = "{}（{}）";
    SPACE = "  ";
    USAGE = "使用率";
    USAGE_ALL = "整机使用率";
    USAGE_WHAT = "所有逻辑处理器不在闲置的时间比例，不按频率加权，所以可能和其他工具的数字不同。";
    PROCESSOR_NUMBER = "处理器 {}";
    PROCESSOR_IN_GROUP = "群组 {} 处理器 {}";
    MEMORY_USED = "使用中";
    MEMORY_FREE = "可用";
    MEMORY_TOTAL = "总量";
    MEMORY_CURVE = "使用中占总量、已提交占上限";
    COMMITTED = "已提交";
    COMMIT_LIMIT = "提交上限";
    COMMITTED_WHAT = "已提交是 Windows 已经答应提供给程序的内存，可能大于实体内存的总量。";
    ACTIVE = "活动时间";
    ACTIVE_WHAT = "活动时间是磁盘不在闲置的时间比例，接近 100% 不代表已经达到最高速度。";
    DISK_READ = "读取";
    DISK_WRITTEN = "写入";
    DISK_CURVE = "读取和写入";
    DISK_KIND = "类型";
    DISK_SIZE = "容量";
    HARD_DISK = "硬盘";
    SOLID_STATE = "固态硬盘";
    VOLUME = "磁盘区 {}:";
    VOLUMES = "磁盘区";
    VOLUME_SPANS = "，同一个磁盘区也在：";
    VOLUME_LOST = "无法确认在哪个磁盘";
    SPACE_ALL = "总容量 ";
    SPACE_FREE = "剩余 ";
    NO_LETTER = "没有盘符";
    LETTER_UNSURE = "没有能确认在这个磁盘上的磁盘区";
    RECEIVED = "接收";
    SENT = "发送";
    RECEIVED_SHORT = "收 ";
    SENT_SHORT = "发 ";
    NETWORK_CURVE = "接收和发送";
    NETWORK_KIND = "种类";
    HARDWARE = "硬件接口";
    VIRTUAL = "虚拟接口";
    TOTAL_WHAT = "只加总硬件接口。虚拟接口没有计入，因为同一份流量可能已经算在硬件接口里。";
    CARD_WHAT = "使用率是最忙的一个引擎，不是各引擎相加。";
    DEDICATED = "专用显存";
    SHARED = "共享显存";
    BATTERY_LEFT = "剩余";
    BATTERY_STATE = "状态";
    CHARGING = "正在充电";
    ON_BATTERY = "使用电池";
    PLUGGED_IN = "已接电源";
    OWN_MODEL = "型号";
    CLOCK = "频率";
    PROCESS_COUNT = "进程";
    THREAD_COUNT = "线程";
    UP = "已开机";
    UP_HOURS = "{} 小时";
    UP_DAYS = "{} 天 {} 小时";
    CORES = "核心";
    COUNT = "{} 个";
    CORES_TWO_KINDS = "{} 个，其中 {} 个是能效核";
    LOGICAL = "逻辑处理器";
    BASE_CLOCK = "基准频率";
    TEMPERATURE = "温度";
    WARNS_AT = "过热警告";
    DISK_NUMBER = "磁盘 {}";
    TOTAL_OF = "{} 个硬件接口";
    CARD_CLOCK = "核心频率";
    POWER = "功耗";
    POWER_OF = " 上限";
    POWER_WHAT = "功耗是占这张显卡功耗上限的比例，不是瓦数。";
    HOTTEST = "最高温度";
    FASTEST = "最高核心频率";
    DOT = " · ";
    SHARED_SHORT = "共享 {}";
    ENGINE_BUSIEST = "最忙的";
    ENGINES = "引擎";
    ENGINES_ALL = "一起看";
    RANGE_1_SHORT = "1 分钟";
    RANGE_10_SHORT = "10 分钟";
    SPECIFICATIONS = "规格";
    MOST = "谁用得最多";
    MOST_OF_DISKS = "所有磁盘合计";
    MOST_OF_NETWORKS = "大约，所有网卡合计";
    MOST_OF_CARD = "只算这张显卡";
    MOST_NONE = "现在没有程序在用";
    MOST_WHAT = "在进程页里按这一项排序";
    RESUMED = "已继续更新";
    PERFORMANCE_PAUSED = "已暂停在 {}，读数仍在记录";
    COPY_ITEM = "复制这个项目";
    /// Of the curves.
    CURVE_LIVES = "即时，关闭后不保留；只记住最近 10 分钟";
    RANGE_IS = "曲线范围：最近 {}";
    AGO = "{}前";
    AGO_BETWEEN = "{}前到{}前";
    AGO_SINCE = "{}前到现在";
    NOW = "现在";
    TOP_IS = "上限 {}";
    HOW_TO_READ = "把指针停在曲线上，或停在曲线后按左右方向键，可以看每一次的读数。";
    HOW_TO_CHOOSE = "用上下方向键换一个逻辑处理器。";
    GAP_IS = "斜线和底下的横条：没有数值";
    LOW_HIGH = "最低 {}，最高 {}";
    NO_GAPS = "没有缺口";
    GAPS_ARE = "缺口共 {}";
    NO_VALUES = "没有数值";
    NO_VALUE_WHY = "没有数值（{}）";
    RECORDED = "已记录 {}";
    IS_PARTIAL = "其中有时没有计入全部接口";
    NOT_READ_YET = "还没有读取";
    NOT_RECORDED = "还没有开始记录";
    GAP_SLEPT = "电脑睡眠或休眠";
    GAP_APART = "两次读取相隔太久，这一段没有采用";
    SECONDS = "{} 秒";
    MINUTES = "{} 分钟";
    MINUTES_SECONDS = "{} 分 {} 秒";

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
    VIEW = "查看方式";
    VIEW_WHAT = "进程页怎样排列进程。";
    VIEW_GROUPS = "分组";
    VIEW_LIST = "列表";
    VIEW_TREE = "树状";
    SORT = "排序的栏位";
    SORT_WHAT = "进程页依哪一栏排序。";
    ORDER = "排序的方向";
    ORDER_WHAT = "没有值的一律排在最后。";
    FALLING = "由大到小";
    RISING = "由小到大";
    SERVICES_SORT = "服务页排序的栏位";
    SERVICES_SORT_WHAT = "服务页依哪一栏排序。";
    SERVICES_ORDER = "服务页排序的方向";
    LINKS_SORT = "连接页排序的栏位";
    LINKS_SORT_WHAT = "连接页依哪一栏排序。";
    LINKS_ORDER = "连接页排序的方向";
    PROCESSES_PAGE = "进程页";
    COLUMNS = "进程页的栏位";
    COLUMNS_WHAT = "名称一定会显示。命令行只在详细资料里显示。";
    PERFORMANCE_PAGE = "效能页";
    RANGE = "曲线范围";
    RANGE_WHAT = "效能页的曲线显示多长的时间。";
    RANGE_1 = "最近 1 分钟";
    RANGE_10 = "最近 10 分钟";
    EACH = "处理器的显示方式";
    EACH_WHAT = "效能页怎样画处理器的曲线。";
    EACH_ALL = "整体";
    EACH_ONE = "各逻辑处理器";
    COLUMN_WHAT = "进程页是否显示这一栏。";
    COLUMN_SHOWN = "显示";
    COLUMN_HIDDEN = "不显示";
    DEFAULT_IS = "默认：{}";
    UNSAVED = "尚未保存";
    LOCKED = "设置已锁定，现在不能修改。";
    IS_NOW = "{}，目前是{}";
    /// Between two sentences.
    NEXT = "\n";
    NEWS_GIVEN_UP = "消息太多，有 {} 条没有读出。";
    LIST = "、";

    // The background, the start with Windows, and the keys (09).
    MENU_OPEN = "打开";
    MENU_BACKGROUND = "后台运行设置";
    MENU_END = "完全结束";
    TRAY_OPEN = "系统监控：主窗口已开启";
    TRAY_BACKGROUND = "系统监控：后台运行中";
    LOOKS = "外观与更新";
    SERVICES_AND_LINKS = "服务与连接";
    OTHERS = "其他";
    THREE = "后台运行、开机启动与快捷键";
    ON = "开启";
    OFF = "关闭";
    NOW_IS = "目前：{}";
    BACKGROUND = "后台运行";
    BACKGROUND_WHAT = "开启后，关闭主窗口时系统监控不结束，只在任务栏的通知区域留下图标；Windows 可能把它收在“显示隐藏的图标”里。FinalTools 启动时，系统监控也会直接在后台启动，不打开窗口。在后台时不读取进程、效能、服务和连接的数据。要完全结束，请在图标上按右键，选“完全结束”；这里的开关不会因此改变，下次 FinalTools 启动时还是会启动。";
    BACKGROUND_NONE = "不可用：这个版本的 FinalTools 还不能让插件留在后台，请先更新 FinalTools";
    BACKGROUND_ASKED = "正在等 FinalTools 回应";
    BACKGROUND_COMING = "已开启，正在等 Windows 建立图标";
    BACKGROUND_FAILED = "已开启，但现在无法使用：Windows 一直没能在通知区域建立图标。关闭主窗口后，系统监控就会结束；下次启动时会再试";
    BACKGROUND_ADMINISTRATOR = "已开启，但以管理员身份运行时没有作用：没有图标，关闭主窗口后就完全结束。从开始菜单以一般权限重新启动 FinalTools，再打开系统监控，就会恢复";
    BACKGROUND_NOT_DONE = "FinalTools 没有照做，后台运行维持原样，请再试一次";
    BACKGROUND_NOTICE = "现在无法使用后台运行：Windows 一直没能在通知区域建立图标。关闭主窗口后，系统监控就会结束。设置没有改变，下次启动时会再试。";
    AUTOSTART = "开机启动";
    AUTOSTART_NONE = "不可用";
    AUTOSTART_WHAT = "插件版没有自己的开机启动项：插件的程序文件放在一般权限可以修改的位置，登记成登录时执行并不安全，要由安装的版本提供。如果 FinalTools 设为随登录启动，而且上面的后台运行已开启，系统监控会随着它在后台运行。那时如果读不到设置，或 FinalTools 以管理员身份运行，系统监控就不会启动，也不会打开窗口。";
    SHORTCUT = "快捷键";
    SHORTCUT_WHAT = "不论正在使用哪个程序，按下这组按键就叫出系统监控的主窗口，不做其他事。系统监控运行期间，其他程序收不到这组按键；系统监控没有运行时，它没有作用。系统监控只向 Windows 登记这一组按键，不监看键盘。";
    SHORTCUT_UNUSABLE = "{}，目前无法使用：{}";
    SHORTCUT_CHANGE = "改选";
    SHORTCUT_ANOTHER = "选择一组按键";
    SHORTCUT_HOW = "要有 Ctrl、Alt、Shift 其中至少两个，再加上一个英文字母、数字或 F1～F11。可以在栏位里直接按下，也可以从清单选择。已被其他程序登记的组合可能不会送到栏位，这时请改用清单。";
    SHORTCUT_FIELD = "按下想用的组合";
    SHORTCUT_FIELD_WHAT = "只有停在这个栏位时才接收按键。按 Tab、Shift+Tab 或 Esc 离开。";
    SHORTCUT_LIST = "从清单选择";
    SHORTCUT_WITH = "先选 Ctrl、Alt、Shift";
    SHORTCUT_KEY = "再选另一个按键，选了就登记";
    SHORTCUT_DONE = "快捷键已改为 {}";
    SHORTCUT_USABLE = "{} 现在可以使用了";
    SHORTCUT_OFF = "快捷键已关闭";
    KEYS_NOT_THESE = "没有采用刚才的组合：{}。原来的设置不变。";
    KEYS_NOT = "没有采用 {}：{}。原来的设置不变。";
    KEYS_WRITE = "在目前安装的键盘布局里，它会输入“{}”，用了就打不出来，请改选";
    KEYS_TOO_FEW = "要有 Ctrl、Alt、Shift 其中至少两个";
    KEYS_OTHER = "另一个按键要是英文字母、数字或 F1～F11";
    KEYS_F12 = "F12 由 Windows 保留";
    KEYS_WINDOWS = "含有 Windows 标志键的组合由 Windows 保留";
    KEYS_TAKEN = "这组按键已被 Windows 或其他程序使用，无法得知是哪一个，请改选";
    KEYS_REFUSED = "Windows 没有登记这组按键，原因不明";

    RESET = "重置所有设置";
    RESET_WHAT = "让所有设置回到默认值，后台运行和快捷键也会关闭；开机启动目前不可用，不会改变。历史记录会关闭，已有的记录都留着。启动项的状态、停用记录、诊断记录、保留的原件和窗口大小不受影响。";
    RESET_ASK = "重置所有设置？";
    RESET_ASK_WHAT = "所有设置都会回到默认值，而且无法复原。后台运行和快捷键也会关闭，快捷键的组合不保留；开机启动目前不可用，不会改变。历史记录会关闭，保留范围回到默认值，已有的记录都留着。启动项的状态、停用记录、诊断记录、保留的原件和窗口状态不变。";
    RESET_DONE = "所有设置都已回到默认值";
    RESET_BUT_BACKGROUND = "其他设置都已回到默认值，但 FinalTools 没有照做，后台运行还开着；请再关闭一次";
    RESET_FAILED = "没有重置，所有设置都维持原样：{}";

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
    WHY_TOO_BIG = "内容超过 1 MB";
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
    RIGHTS_WHAT = "系统监控的窗口没有管理员权限。需要管理员身份的事，由装在 Program Files 里的小程序去做：读取由服务做，只读取；安装与移除它和处理器温度的驱动、启动与停止服务、改所有用户的启动项、结束别的账号或 Windows 服务账号的进程，每一次 Windows 都会先问你，做完那一件就结束。在设置里关掉“用管理员身份读取”后，后面三件也不会做。不提供“以管理员重新打开”：插件的程序文件放在一般权限可以修改的位置，从那里提高权限不安全。受保护的进程，用管理员身份也不能结束。";
    INFO = "诊断信息";
    INFO_WHAT = "回报问题时可以附上。会先让你看到全部文字，确认后才放进剪贴板。";
    INFO_COPY = "复制诊断信息";
    INFO_PROGRAM = "系统监控 {}，Windows 组建 {}，{}";
    INFO_SETTING = "{}：{}";
    INFO_LOCKED = "设置：已锁定";
    INFO_HISTORY = "历史记录：{} 笔，共 {}。{}";
    INFO_UNSAVED = "尚未保存的设置：{} 项";
    INFO_LOG = "诊断记录：{} 个文件，共 {}。最近的事件（时间是 UTC）：";
    INFO_NO_LOG = "诊断记录：无法取得";
    INFO_ASK = "复制以下全部文字？";
    INFO_ASK_WHAT = "剪贴板会得到和下面完全相同的文字。";
    INFO_TEXT = "诊断信息全文";
    INFO_COPIED = "诊断信息已复制";
    INFO_NOT_COPIED = "没有复制：剪贴板正被其他程序使用，请再试一次";

    // The history (10).
    HISTORY_PAGE = "历史";
    HISTORY = "历史记录";
    HISTORY_WHAT = "开启后，每分钟把整台电脑的概况保存在这台电脑上：处理器、内存、磁盘、硬件网络接口、显卡和电池的平均值与最大值，以及当时最忙的进程的名称、编号和建立时间。不保存命令行、环境变量、窗口标题、路径、账号、电脑名称、IP 地址、网卡地址、无线网络名称、磁盘序号，也不保存服务和连接。内容没有加密，只有目前的账号可以读取。主窗口开着或最小化时都记录；没有主窗口时，只有后台运行也已开启、而且系统监控正在后台，才继续记录。关闭后立即停止，已有的记录都留着。";
    HISTORY_OFF = "关闭";
    HISTORY_ON = "开启";
    HISTORY_WHERE = "放在 {}";
    KEEP = "保留范围";
    KEEP_WHAT = "以实际记录的时间计算，不是日历天数：每天只使用 8 小时的电脑，30 天份约等于 90 个日历天。超出时自动删除最旧的，每次最多 1 小时；要删除更多时会先问你。合计不超过 200 MB，先达到这个上限时，实际能保留的比选择的少。";
    KEEP_7 = "7 天份（168 小时）";
    KEEP_30 = "30 天份（720 小时）";
    KEEP_90 = "90 天份（2,160 小时）";
    KEEP_SAVED = "保留范围已改为 {}";
    KEEP_NOT_SAVED = "保留范围没有改变：{}。没有删除任何记录，需要时请再选一次。";
    KEEP_SUBSTITUTE = "目前用的是默认的保留范围，不是你选的，所以不会自动删除任何记录。选择一个保留范围后才恢复。";

    /// How much was recorded.
    HOURS = "{} 小时";
    HOURS_MINUTES = "{} 小时 {} 分钟";
    DAYS = "{} 天";
    DAYS_HOURS = "{} 天 {} 小时";

    HISTORY_NONE = "还没有历史记录";
    HISTORY_WHO = "刚才是谁卡住了电脑？";
    HISTORY_START = "开始记录";
    HISTORY_ABOUT = "历史记录每分钟保存一笔整台电脑的概况，让你回头查看某个时间的状况和当时最忙的进程。它默认关闭，和效能页的曲线是两份独立的数据。";
    HISTORY_TO_SETTINGS = "前往设置";
    HISTORY_FIRST_SOON = "开启后 2 分钟内会出现第一笔";
    HISTORY_GO = "查看历史";
    RECORDS = "正在记录";
    RECORDS_NOT = "没有在记录：{}";
    RECORDS_WAIT = "正在记录。有 {} 笔还在内存里等待保存：存放历史记录的磁盘在休眠，或者没有其他程序在使用，系统监控不会为了保存而唤醒它。最多等 60 笔，再多时放弃最旧的。";
    STOP_OFF = "历史记录已关闭";
    STOP_SETTINGS = "暂时读不到历史记录的设置";
    STOP_LOCKED = "历史记录已锁定";
    STOP_FULL = "已达到 200 MB 的空间上限，而且现在不能自动删除旧的记录";
    STOP_FAILED = "无法保存，{}。每分钟会再试一次，已有的记录不变";
    STOP_BUSY = "暂时读不到历史记录，{}。会自动再试，已有的记录不变";
    HISTORY_IS = "最早 {}，最新 {}；共记录 {}，占用 {}";
    HISTORY_STAYS = "已有的 {}都还在，仍然可以查看，也可以在这里清除。";
    HISTORY_SHORT = "空间上限先到：在 200 MB 之内，目前只能保留约 {}，比选择的保留范围少。";
    HISTORY_READING = "正在读取历史记录…";
    HISTORY_BUSY = "暂时读不到历史记录：{}。会自动再试，已有的记录不变。";
    HISTORY_BROKEN = "历史记录有损坏或无法辨认的部分，已经锁定：不写入、不删除，也不修改原件。仍能辨认的部分可以查看。可以先不处理，其他功能照常。";
    HISTORY_NEWER = "历史记录可能来自较新的版本，已经锁定：不写入、不删除，也不修改原件。仍能辨认的部分可以查看。可以先不处理，其他功能照常。";
    HISTORY_LOCKED_NOTICE = "历史记录已锁定，没有在记录。原来的内容没有改变，可以在历史页处理。";
    HISTORY_STOPPED_NOTICE = "历史记录没有在记录：{}。";
    HISTORY_GOES_ON = "历史记录已恢复记录";

    OVER_RANGE = "有较旧的记录超出保留范围，尚未删除。";
    OVER_SPACE = "有较旧的记录超出空间上限，尚未删除。";
    OVER_LARGEST = "最大的保留范围也放不下全部的记录，所以它们继续留着，等你确认。";
    OVER_LOOK = "查看并确认删除";
    OVER_WIDEN = "改为较大的保留范围：{}";
    OVER_WIDEN_NONE = "改为较大的保留范围";
    OVER_IS_LARGEST = "已经是最大的保留范围";
    OVER_SETTINGS_LOCKED = "设置已锁定，要先在上方的提醒里选择怎么恢复设置";

    HISTORY_CLEAR = "清除所有历史记录";
    HISTORY_CLEAR_LOCKED = "历史记录已锁定，不能清除；可以改用“保留原件并重新开始记录”";
    HISTORY_DELETE_ASK = "删除较旧的历史记录？";
    HISTORY_DELETE_WHAT = "会删除从 {} 到 {} 的记录，共 {}，约 {}。删除后留下 {}。无法复原。";
    HISTORY_DELETE_SETS = "目前用的是默认的保留范围。确认后，会先把 {} 保存为你的选择，保存成功才开始删除。";
    HISTORY_DELETE_NARROWS = "确认后，会先把保留范围保存为 {}，保存成功才开始删除。";
    HISTORY_DELETE_CONFIRM = "删除较旧的 {}";
    HISTORY_CLEAR_ASK = "清除所有历史记录？";
    HISTORY_CLEAR_WHAT = "会删除从 {} 到 {} 的所有记录，共 {}，占用 {}。无法复原。确认框开着期间新增的记录会留着。";
    HISTORY_CLEAR_NOT_ORIGINALS = "不包含保留的 {} 份历史记录原件，它们可以在设置页清除。";
    HISTORY_CLEAR_CONFIRM = "清除全部 {}";
    HISTORY_DELETED = "已删除较旧的 {}，留下 {}";
    HISTORY_CLEARED = "历史记录已清除";
    HISTORY_NOTHING_OVER = "现在没有需要删除的记录";
    HISTORY_NOTHING = "现在没有历史记录可以清除";
    HISTORY_CHANGED = "没有删除：列出的那一段已经改变。请再查看一次。";
    HISTORY_CHANGED_AGAIN = "列出的那一段已经改变，所以没有删除。下面是现在的内容。";
    HISTORY_CHANGED_ORIGINALS = "没有重新开始：保留的原件已经改变。请再选一次。";
    HISTORY_LEFT = "没有全部删除：要删除的还剩 {}，{}。可以再试一次。";
    HISTORY_NOT_LOCKED = "没有删除：历史记录已锁定";
    HISTORY_NOT_BUSY = "没有删除：暂时读不到历史记录，{}";

    HISTORY_RESTART = "保留原件并重新开始记录";
    HISTORY_RESTART_ASK = "重新开始记录？";
    HISTORY_RESTART_WHAT = "会先把现在的历史记录原封不动地另外保留，再从空白开始。原件最多留 3 份，所以会删除最旧的一份：{}（{}），无法复原。目前保留的有 {} 份，共 {}。";
    HISTORY_RESTART_CONFIRM = "删除最旧的一份并重新开始";
    HISTORY_RESTART_WHAT_SOME = "会先把现在的历史记录原封不动地另外保留，再从空白开始。原件最多留 3 份，所以会删除最旧的 {} 份：{}（共 {}），无法复原。目前保留的有 {} 份，共 {}。";
    HISTORY_RESTART_CONFIRM_SOME = "删除最旧的 {} 份并重新开始";
    HISTORY_RESTARTED = "已经重新开始。原件保留在 {}，大小 {}。";
    HISTORY_RESTARTED_LEFT = "要删除的旧原件没有全部删除，{}。可以在设置里清除。";
    HISTORY_NOT_RESTARTED = "没有重新开始：无法另外保留原件。{}。历史记录和已有的原件都没有改变。";
    HISTORY_ORIGINALS = "保留的历史记录原件";
    HISTORY_ORIGINALS_WHAT = "历史记录损坏或无法辨认时，可以选择另外保留原件再重新开始，最多 3 份。";
    HISTORY_ORIGINALS_CLEAR = "清除历史记录原件";
    HISTORY_ORIGINALS_ASK = "清除所有历史记录原件？";
    HISTORY_ORIGINALS_CLEAR_WHAT = "会删除以下 {} 份原件，共 {}，无法复原。目前的历史记录不变。";
    HISTORY_ORIGINALS_CLEARED = "历史记录原件已清除";
    HISTORY_ORIGINALS_NOT = "没有清除历史记录原件：{}";
    HISTORY_ORIGINALS_LEFT = "还有 {} 份历史记录原件没能删除：{}";

    // Looking back.
    HISTORY_ASLEEP = "存放历史记录的磁盘正在休眠。读取会唤醒它。";
    HISTORY_WAKE = "仍要读取";
    SPAN = "长度";
    SPAN_HOUR = "1 小时";
    SPAN_DAY = "24 小时";
    SPAN_WEEK = "7 天";
    SPAN_ALL = "全部";
    SPAN_WHAT = "以记录的时间计算，从最新一笔往前；7 天是 168 小时";
    EARLIEST = "最早";
    GO_EARLIER = "更早";
    LATER = "更晚";
    NEWEST = "最新";
    IS_EARLIEST = "已经在最早的位置";
    IS_NEWEST = "已经在最新的位置";
    HISTORY_ITEMS = "历史项目";
    IS_NOT_THERE = "目前没有接上";
    MAYBE_THERE = "还不确定目前有没有接上";
    HISTORY_AVERAGE = "平均值";
    HISTORY_MOST = "最大值";
    HISTORY_IN_USE = "使用中的内存";
    HISTORY_READ = "读取";
    HISTORY_WRITTEN = "写入";
    HISTORY_CARD_MEMORY = "专用显存";
    HISTORY_CHARGE = "剩余百分比";
    HISTORY_GAP_IS = "斜线是没有数值的时段，不是 0。超过 1 小时的缩成固定宽度。";
    HISTORY_MARKS = "竖线顶端的实心方块是重新开机，空心方块是系统时间改变。";
    HISTORY_HOW = "这些是过去的记录。点曲线就能看那一分钟谁最忙；也可以用左右方向键一笔一笔看，Home 和 End 到这段范围的两端。";
    HISTORY_NOT_ALL = "名称里的账号名称、电脑名称和 IP 地址，在保存时就已换成代称。";
    HISTORY_FROM_TO = "{} 至 {}";
    /// What there is of a line in what is shown.
    HISTORY_SUMMARY = "平均值最低 {}，最大值最高 {}（{}）";
    HISTORY_NO_VALUES = "这段范围没有数值";
    HISTORY_NO_GAPS = "没有缺口";
    HISTORY_GAPS = "缺口合计 {}";
    HISTORY_UNSURE = "另有 {} 处缺口长度无法确认";
    LENGTH_UNSURE = "长度无法确认";
    HISTORY_BATTERY = "这段范围最后的电池状态：{}";
    HISTORY_BATTERY_ALSO = "期间也出现过：{}";
    CHARGE_CHANGED = "这一分钟内改变过";
    CHARGE_UNKNOWN = "状态不明";

    TIMELINE = "时间轴";
    TIMELINE_WHAT = "这段范围里的每一段记录与缺口，依记录的先后排列";
    TIMELINE_PART = "{} 至 {}，记录 {}";
    TIMELINE_GAP = "缺口 {}：{}";
    TIMELINE_LOST = "无法读取：约 {} 笔";
    TIMELINE_LOST_ALL = "无法读取";
    RESTARTED_HERE = "重新开机";
    CLOCK_SET_HERE = "系统时间改变";

    TODAY_AT = "今天 {}";
    YESTERDAY_AT = "昨天 {}";
    HISTORY_THEN = "{}，";
    HISTORY_BUSIEST = " 最忙";
    HISTORY_PEAK = "最忙的时刻";
    HISTORY_PEAK_WHAT = "到这段范围里{}最高的那一分钟";
    HISTORY_PAST = "过去的记录";
    HISTORY_AT = "{}，过去的记录";
    HISTORY_VALUE = "平均 {}，最大 {}";
    HISTORY_SECONDS = "只有 {} 秒有数值";
    HISTORY_ALL_SECONDS = "{} 秒都有数值";
    HISTORY_ONLY = "这一笔只有 {} 秒";
    HISTORY_OF = "总量 {}";
    HISTORY_PARTIAL = "有接口的数值没有计入";
    HISTORY_GAP = "缺口：{}";
    HISTORY_GONE = "选取的那一笔已经删除，所以不再选取任何一笔。";
    WHY_NOT_RUNNING = "系统监控没有在运行";
    WHY_HISTORY_OFF = "历史记录已关闭";
    WHY_SLEPT = "电脑在睡眠";
    WHY_DEVICE_ASLEEP = "设备休眠中";
    WHY_NO_VALUE = "无法取得";
    WHY_NOT_SAVED = "无法保存";
    WHY_NO_SETTINGS = "设置无法读取";
    WHY_LOCKED = "历史记录锁定";
    WHY_UNKNOWN = "原因不明";
    WHY_ABSENT = "无法取得：当时没有接上，或还认不出是哪一个";
    WHY_UNREADABLE = "无法读取";
    WHY_NOT_LOADED = "正在载入…";

    BUSIEST = "当时最忙的进程";
    BUSIEST_WHAT = "各项依这一分钟的平均值列出最高的 5 个。只供回顾，不能从这里结束或前往进程。存在时间短于读取间隔（10 秒）的进程可能不出现。";
    BUSIEST_PROCESSOR = "处理器";
    BUSIEST_MEMORY = "内存（专用工作集）";
    BUSIEST_MOVED = "读写";
    BUSIEST_NONE = "没有可以列出的进程";
    BUSIEST_UNCOUNTED = "有 {} 个进程没有计入";
    BUSY_SHORT = "编号 {}，{}";
    BUSY_ONE = "编号 {}，建立于 {}，{}";
    BUSY_BOOT = "第 {} 次开机";
    BUSY_BOOTS = "开机次序从现有记录里最早的一次算起；这一笔的那次开机始于 {}。";
    NO_NAME = "名称没有保存";

    PRIVACY_HISTORY = "历史记录：开启后，每分钟一笔（{}）。内容是处理器、内存、磁盘、硬件网络接口、显卡和电池的平均值、最大值和有数值的秒数，设备的名称，以及处理器、内存、读写各最忙的 5 个进程的名称、编号、建立时间、是哪一次开机和用量。设备另外用一个还原不出序号或网卡地址的数字来认出是不是同一个。名称里的账号名称、电脑名称和 IP 地址在保存前就换成代称；不检查名称里是否写了命令，刚好有时会照原样保存。不保存命令行、环境变量、窗口标题、账号、电脑名称、IP 地址、网卡地址、无线网络名称、磁盘序号、进程的路径、说明和公司，也不保存服务和连接。没有加密。超过你选的保留范围或 200 MB 时，自动删除最旧的，每次最多 1 小时；可以在历史页和设置页全部清除。";
    PRIVACY_HISTORY_KEPT = "历史记录的原件：历史记录损坏或无法辨认、而你选择重新开始时，另外保留的原件，最多 3 份（{}）。可以在设置页全部清除。";

    // Privacy.
    PRIVACY_NOTHING_SENT = "不送出任何数据";
    PRIVACY_NOTHING_SENT_WHAT = "系统监控不连接网络、不接受连接、不检查更新，也不把 IP 地址查成名称。插件商店的列表和插件的更新，由 FinalTools 自己联网取得。";
    PRIVACY_WHERE = "数据放在哪里";
    PRIVACY_WHERE_WHAT = "全部在这台电脑上，文件夹是 {}（%LOCALAPPDATA% 是你的账号自己的位置）。只有目前的 Windows 账号可以读取；没有加密。用管理员身份的程序仍然可能取得它们。";
    /// When it is not certain who may read them.
    PRIVACY_WHERE_UNSURE = "全部在这台电脑上，文件夹是 {}（%LOCALAPPDATA% 是你的账号自己的位置）。没能确认只有目前的 Windows 账号可以读取：谁能读取由这个文件夹的权限决定，请检查。没有加密。用管理员身份的程序也可能取得它们。";
    PRIVACY_KINDS = "保存哪些数据";
    PRIVACY_SETTINGS = "设置：你在设置页选的值，以及上一份可用的设置（{}）。一直保留，“重置所有设置”会让它回到默认值。不含命令行、账号、电脑名称或 IP 地址。";
    PRIVACY_FRAME = "窗口状态：大小、位置、是否最大化、上次停留的页面，以及进程页的栏宽（{}）。每次关闭时更新。";
    PRIVACY_STARTUP = "停用记录：由系统监控停用的启动项的原名、来源、停用时间、停用前后 Windows 保存的启用状态，以及一个用来核对内容有没有改变的摘要（{}）。原名会照样保留，即使里面刚好有账号名称或命令；不含启动命令、路径和文件内容，也不能从摘要还原出来。重新启用后就删除。";
    PRIVACY_LOG = "诊断记录：时间、事件种类和错误代码（{}）。合计不超过 10 MB，超过时先删最旧的；可以在设置页全部清除。";
    PRIVACY_KEPT = "保留的原件：无法辨认的设置和停用记录，各最多 3 份（{}）。可以在设置页全部清除。";
    PRIVACY_RUNNING = "运行标记：这次运行的两个进程（图标和主窗口）的编号和开始时间，以及打开它们的 FinalTools 的进程编号和开始时间（{}），用来知道上次有没有正常结束。正常关闭时删除。";
    PRIVACY_CURVES = "效能页的曲线不保存：只在内存里，最多最近 10 分钟，关闭窗口后就没有了；和历史记录是两份独立的数据。";
    PRIVACY_LINKS = "服务和连接不保存：只在看着的时候读取，消失后没有记录。IP 地址只照样显示，不查询它属于谁，也不查成名称。";
    PRIVACY_BACKGROUND = "在后台时：没有开启历史记录时，只有任务栏的图标和快捷键，不读取进程、效能、服务或连接的数据，也不保存任何新的内容。开启历史记录时，每 10 秒读取一次记录需要的数据，每分钟保存一笔。";
    PRIVACY_HEAT = "用管理员身份读取时，系统监控向自己的小服务读取处理器温度、每条连接收发了多少字节，以及程序的账号和位置。只读字节数和两端的地址，不看传送的内容；别的账号和管理员程序的命令行也不读取。这台电脑上登录的账号都能从服务读到这些。服务不接受指令、不联网，也不写任何文件。";
    PRIVACY_KEYS = "键盘：系统监控不监看键盘，也不记录按键。快捷键只向 Windows 登记你选的那一组，由 Windows 在它被按下时通知。选的组合保存在设置里，不写进诊断记录，也不放进诊断信息。";
    PRIVACY_DELETE = "怎么全部删除";
    PRIVACY_DELETE_WHAT = "从 FinalTools 移除系统监控时，会问你要保留还是删除这些数据。也可以随时关闭系统监控，再自己删除上面的文件夹。两种做法都不改变任何启动项：由系统监控停用的，仍然是停用。";
    PRIVACY_CLIPBOARD = "复制与记录";
    PRIVACY_CLIPBOARD_WHAT = "一般复制不包含命令行和账号，其他文字里的账号名称、电脑名称和 IP 地址会换成代称。一般复制和历史记录不检查名称等文字里是否写了命令；刚好有时，会照原样保留。要复制命令行，只能用详细资料里的“复制命令行”；要复制连接的远程地址，只能用详细资料里的“复制远程地址”。这两种都不进入 Windows 的剪贴板历史记录，也不同步到其他设备。服务的命令行和执行账号不能复制。";

    // The temperature of the processor.
    HEAT = "处理器温度";
    HEAT_WHAT = "Windows 不提供处理器温度，要装一个驱动程序才读得到。安装会放进开源的 PawnIO 驱动，由读取服务去问它；服务只在系统监控开着时运行，不接受任何指令，也不联网。移除时只移除这个驱动。";
    HEAT_INSTALL = "安装";
    HEAT_REMOVE = "移除";
    HEAT_INSTALLING = "正在安装。请在 Windows 的询问里选择是否允许";
    HEAT_REMOVING = "正在移除。请在 Windows 的询问里选择是否允许";
    HEAT_IMPOSSIBLE = "这台电脑的处理器不支持";
    HEAT_MISSING = "没有安装";
    HEAT_IS = "已安装，现在 {}";
    HEAT_IS_THERE = "已安装，正在读取";
    HEAT_SILENT = "已安装，但现在读不到：{}";
    HEAT_INSTALLED = "处理器温度装好了，在效能页的处理器里看得到。";
    HEAT_REMOVED = "PawnIO 驱动移除了，不再显示处理器温度。";
    HEAT_OF_OTHERS = "PawnIO 驱动不是系统监控装上的，由装它的程序移除";
    HEAT_NEEDS_READER = "要先打开“用管理员身份读取”";
    HEAT_RESTART = "已经完成，重新启动 Windows 之后才完全生效。";
    HEAT_NOT_INSTALLED = "处理器温度没有装好：{}。其他功能照常使用，随时可以在设置里再装。";
    HEAT_NOT_REMOVED = "处理器温度没有完全移除：{}。";
    HEAT_REFUSED = "Windows 询问时没有允许";
    HEAT_NOT_ADMINISTRATOR = "没有管理员权限";
    HEAT_FILES = "写不进或删不掉它的文件";
    HEAT_DRIVER = "PawnIO 驱动的安装程序没有成功";
    HEAT_SERVICE = "Windows 不让服务停止或建立";
    HEAT_BUSY = "另一次安装或移除还没有结束";
    HEAT_KEPT_DRIVER = "PawnIO 驱动没能移除，可能有别的程序正在用它。先关闭那个程序再试一次；也可以到 Windows 设置的“应用”里移除“系统监控的读取服务”";
    HEAT_NOT_RESTORED = "中途失败，而且没能完全恢复成原来的样子。可以再装一次，或在 Windows 设置的“应用”里移除“系统监控的读取服务”";
    HEAT_NOT_RESTORED_RESTART = "中途失败，而且没能完全恢复成原来的样子。先重新启动 Windows，PawnIO 驱动才移除得完；之后可以再装一次，或在 Windows 设置的“应用”里移除“系统监控的读取服务”";
    HEAT_BACK_AT_RESTART = "中途失败，已经恢复成原来的样子，但 PawnIO 驱动要到重新启动 Windows 之后才移除完";
    HEAT_UNSURE = "读不到 PawnIO 驱动是否在这台电脑上，所以没有动它";
    /// How Windows calls it, among the programs and the services.
    HEAT_PROGRAM = "系统监控的读取服务";
    HEAT_PROGRAM_WHAT = "系统监控开着时，把一般权限读不到的系统数据报给它：处理器温度、每条连接的收发、程序的账号和位置。只读取，没人使用时自己结束。";
    READER = "用管理员身份读取";
    READER_WHAT = "看得到所有程序的账号和位置、准确的网络用量，以及每条连接正在用多少网速。由一个小服务读取，只在系统监控开着时运行；它只读取，不改动任何东西，也不接受任何指令。打开后还可以启动或停止服务、改所有用户的启动项、结束 Windows 的进程，每一次 Windows 都会再问你。";
    READER_ON = "打开";
    READER_REMOVE = "移除服务";
    READER_IS_ON = "已打开";
    READER_IS_OFF = "已关闭。只看得到你自己账号的程序，网络是估算";
    READER_IS_OFF_THERE = "已关闭，服务还在这台电脑上，但不会运行";
    READER_MISSING = "读取服务还没有安装，现在用一般权限读取";
    READER_OLDER = "读取服务是旧版，或无法确认版本。更新前用一般权限读取";
    READER_INSTALLING = "正在安装读取服务。请在 Windows 的询问里选择是否允许";
    READER_REMOVING = "正在移除读取服务。请在 Windows 的询问里选择是否允许";
    READER_INSTALLED = "已打开管理员。";
    READER_REMOVED = "读取服务移除了，现在用一般权限读取。";
    READER_NOT = "没有打开管理员：{}。一般权限能读的照常显示，随时可以在设置里打开。";
    READER_NOT_REMOVED = "读取服务没有完全移除：{}。";
    READER_LATER_SAID = "没有打开管理员，随时可以在设置里打开。";
    READER_OFF_SAID = "已关掉管理员。";
    READER_BADGE = "管理员";
    READER_BADGE_WHAT = "正在用管理员身份读取，可以在设置里关掉";
    READER_NOTE = "打开管理员后，可以看到每条连接正在用多少网速";
    READER_ASK = "系统监控会用管理员身份";
    READER_ASK_WHAT = "这样才看得到整台电脑，像任务管理器那样。";
    READER_ALL = "所有程序的数据";
    READER_ALL_WHAT = "包括 Windows 自己的，不只是你打开的";
    READER_LINKS = "每条连接的网速";
    READER_LINKS_WHAT = "谁在下载、谁在上传、连到哪里";
    READER_ONLY = "只读取，不改动";
    READER_ONLY_WHAT = "由一个小服务读取，只在系统监控开着时运行，不接受任何指令";
    READER_HEAT_WHAT = "会另外装上开源的 PawnIO 驱动，可以不装";
    READER_ONCE = "接下来 Windows 会问一次，发布者显示为“未知”。之后打开不再问，设置里随时可以关掉。";
    READER_THERE = "读取服务已经在这台电脑上，Windows 不会再问。设置里随时可以关掉。";
    READER_GO = "继续";
    READER_LATER = "先不用";
    READER_OFF = "关闭";
    READER_ASKED = "问过是否用管理员身份读取";
    READER_ASKED_NOT = "还没有";
    READER_ASKED_YES = "问过了";

    // As the plug-in is removed.
    REMOVE_TITLE = "移除系统监控";
    REMOVE_READING = "正在读取停用记录";
    REMOVE_STAY_OFF = "下面 {} 个启动项由系统监控停用，移除之后会维持停用。目前还在的，可以在 Windows 设置里“应用”的“启动”页面重新启用；也可以先取消移除，在系统监控里启用。";
    REMOVE_LIST = "会维持停用的启动项";
    REMOVE_GONE = "目前不存在，重新建立后可能仍是停用";
    REMOVE_UNKNOWN = "暂时无法确认它是否还在";
    REMOVE_UNSURE = "读不到它目前的启用状态";
    REMOVE_HAS_MORE = "停用记录读不到、无法辨认，或有不认得的部分，所以可能还有由系统监控停用但这里列不出来的启动项。可以在 Windows 设置里“应用”的“启动”页面查看。";
    REMOVE_DATA = "你的数据";
    REMOVE_KEEP = "保留数据";
    REMOVE_KEEP_WHAT = "留在 {}，重新安装后可以继续使用";
    REMOVE_DELETE = "删除数据";
    REMOVE_DELETE_WHAT = "删除目前 Windows 账号的设置、窗口状态、停用记录、历史记录、诊断记录和保留的原件，无法复原";
    REMOVE_OTHERS = "两种选择都不改变任何启动项。这台电脑如果有其他账号，它们也可能有由系统监控停用的启动项和自己的数据；这里没有列出，也不会删除。";
    REMOVE = "移除";
    REMOVE_DELETING = "正在删除数据";
    REMOVE_HEAT = "读取服务和随它装上的 PawnIO 驱动会一起移除，Windows 会问你是否允许。驱动如果不是随它装上的，会留着。";
    REMOVE_HEAT_GOING = "正在移除读取服务。请在 Windows 的询问里选择是否允许";
    REMOVE_HEAT_LEFT = "读取服务还没有移除";
    REMOVE_HEAT_LEFT_WHAT = "{}。可以再试一次；也可以先移除系统监控，之后在 Windows 设置的“应用”里移除“系统监控的读取服务”。它留着时不会自己运行。";
    REMOVE_HEAT_AGAIN = "再试一次";
    REMOVE_ANYWAY = "照样移除系统监控";
    REMOVE_LEFT = "有数据没能删除";
    REMOVE_LEFT_WHAT = "系统监控会照常移除，但还有 {} 项留在 {}。其中可能有不是系统监控建立的文件，请看过之后自己删除：";
    REMOVE_LEFT_MORE = "还有 {} 项";
    REMOVE_LEFT_UNSURE = "其中有文件夹读不完整，或连到了别的位置，所以里面可能还有没列出的文件。连到别处的文件夹没有进去删除。";
    DONE = "完成";
    REMOVE_OPEN = "系统监控还开着，所以没有移除。请先关闭它的窗口，再移除一次。";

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
        ALL_COMMITTED = "已提交";
        ALL_LIMIT = "提交上限";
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
