//! Every word a person can see or hear, in one place (SM-REQ-143, C10), in Chinese and in English. A test looks through the
//! other files for words that are not here.

use gpui::SharedString;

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

    /// The names of keys, which are the same in every language ([`crate::keys`]).
    pub(crate) const fn of_keys(text: &'static str) -> Word {
        Word::new(text, text)
    }

    /// What is written to the disk in the place of it, whatever language is shown.
    pub(crate) const fn stored(self) -> &'static str {
        self.zh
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

/// A reason as a sentence of its own.
pub fn sentence(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + letters.as_str()
}

/// The language for tests: marked at both ends, and half as long again.
#[cfg(any(test, feature = "trial"))]
fn pseudo(text: &str) -> String {
    // One language: these marks are what the language for tests is.
    let more = text.chars().count().div_ceil(2).saturating_sub(2);
    format!("［{text}{}］", "字".repeat(more))
}

macro_rules! words {
    ($($(#[$note:meta])* $name:ident = $zh:literal, $en:literal;)+) => {
        $($(#[$note])* pub const $name: Word = Word::new($zh, $en);)+
        #[cfg(test)]
        pub(super) const ALL: &[Word] = &[$($name),+];
    };
}

words! {
    NAME = "系统监控", "System Monitor";
    TITLE_ADMINISTRATOR = "系统监控（管理员）", "System Monitor (Administrator)";
    ADMINISTRATOR = "管理员", "Administrator";
    ADMINISTRATOR_WHY = "权限来自以管理员身份运行的 FinalTools，关闭这个窗口后就结束。", "These rights come from FinalTools, which is running as administrator, and end when you close this window.";
    /// Beside the mark, when the program would stay otherwise (SM-REQ-924).
    ADMINISTRATOR_ENDS = "关闭后会完全结束，不会留在后台。", "Closing the window quits it completely. It won’t stay in the background.";
    PAGES = "页面", "Pages";

    // The overview of this computer, and what is shared of it.
    OVERVIEW = "系统概览", "Overview";
    OVERVIEW_SAVE = "存储为 .md…", "Save as .md…";
    OVERVIEW_SAVED = "已存储为 Markdown 文件", "Saved as a Markdown file";
    SYS_PICTURE = "存储为 PNG…", "Save as PNG…";
    SYS_PICTURE_FILE = "电脑配置.png", "PC specs.png";
    SYS_PICTURE_SAVED = "已存储图片，内容是“整机”页的重点", "Image saved with the highlights from This PC";
    SYS_PICTURE_PICK = "图片只放“整机”页的重点。请至少打开处理器、内存、显卡、显示器、存储、系统、主板、网络其中一项", "The image shows only the highlights from This PC. Turn on at least one of CPU, Memory, GPU, Display, Storage, System, Motherboard, or Network";
    SYS_PICTURE_BY = "由 FinalTools 系统监控生成 · {}", "Made with System Monitor for FinalTools · {}";
    OVERVIEW_FAILED = "没有存储：写不进那个位置，或已有同名的文件。请换一个文件名或文件夹。", "Couldn’t save. That location can’t be written to, or a file with that name is already there. Try another name or folder.";
    OVERVIEW_PRIVACY = "不含账号、计算机名、IP、MAC、Wi-Fi 名称和序列号；设备名称原样保留，共享前请看一眼。", "Leaves out accounts, the PC name, IP and MAC addresses, Wi-Fi names, and serial numbers. Device names are kept as they are, so take a look before you share.";
    OVERVIEW_UPTIME = "已运行 {} 天 {} 小时", "Up for {} [day|days] {} [hour|hours]";
    OVERVIEW_BOARD = "主板", "Motherboard";
    OVERVIEW_DISPLAY = "显示器", "Display";
    OVERVIEW_SIZE = "{} × {}", "{} × {}";
    OVERVIEW_CORES = "{} 核心 · {} 线程", "{} [core|cores] · {} [thread|threads]";
    OVERVIEW_PRIVATE = "无法确认账号和计算机名，暂时无法生成配置。", "The account and PC names couldn’t be confirmed, so the specs can’t be put together right now.";
    OVERVIEW_FILE = "电脑配置.md", "PC specs.md";
    OVERVIEW_DETAIL = "{} · {}", "{} · {}";
    SYS_SUMMARY = "整机", "This PC";
    SYS_ANTIVIRUS = "防病毒", "Antivirus";
    SYS_FIREWALL = "防火墙", "Firewall";
    SYS_HEALTH_GOOD = "正常", "Good";
    SYS_HEALTH_POOR = "需要处理", "Needs attention";
    SYS_HEALTH_UNWATCHED = "Windows 没有监控", "Not monitored by Windows";
    SYS_HEALTH_RESTS = "暂时停用", "Snoozed";
    SYS_UPDATES = "已安装的更新", "Installed updates";
    SYS_BROWSER = "默认浏览器", "Default browser";
    SYS_HYPERVISOR = "开启（虚拟机监控程序正在运行）", "On (a hypervisor is running)";
    SYS_SYSTEM = "系统", "System";
    SYS_STORAGE = "存储", "Storage";
    SYS_PERIPHERALS = "音频与外设", "Audio & Devices";
    SYS_SHARE = "共享配置", "Share Specs";
    SYS_CPU_TEMP = "处理器温度", "CPU temperature";
    SYS_BOARD_TEMP = "主板温度", "Motherboard temperature";
    SYS_DISK_TEMP = "硬盘温度", "Disk temperature";
    SYS_GPU_HOT = "显卡热点", "GPU hot spot";
    SYS_LIFE = "硬盘剩余寿命", "Disk life remaining";
    SYS_SMART = "SMART 故障", "SMART failure";
    SYS_SMART_WARN = "SMART 警告", "SMART warning";
    SYS_ALARM = "已触发", "Triggered";
    SYS_CLEAR = "未触发", "Not triggered";
    SYS_SESSION_ACTIVE = "活动", "Active";
    SYS_SESSION_OFF = "已断开", "Disconnected";
    SYS_PRIVATE_MAY = "读取 Wi-Fi 名称时，Windows 可能会要求位置权限。", "Windows may ask for location access when the Wi-Fi name is read.";
    SYS_WIFI_NAME = "无线网络名称", "Wi-Fi name";
    SYS_WIFI_SECURITY = "无线安全", "Wi-Fi security";
    SYS_PROTECTED = "已加密", "Encrypted";
    SYS_OPEN_NET = "未加密", "Not encrypted";
    SYS_SENSOR_STALE = "共享读数已过期，请检查 HWiNFO。", "The shared readings are out of date. Check HWiNFO.";
    SYS_SOFTWARE = "软件与桌面", "Software & Desktop";
    SYS_GRAPHICS = "图形与编解码", "Graphics & Codecs";
    SYS_HEALTH = "温度与接口", "Temperatures & Links";
    SYS_PRIVATE = "本机隐私", "Private";
    SYS_PRIVATE_NOTE = "含账号、网络地址、桌布路径和媒体信息，只在这里显示。切换分类或最小化窗口后就隐藏，不会进入共享的内容。", "Accounts, network addresses, the wallpaper’s path, and media are shown only here. They’re hidden when you leave this page or minimize the window, and they’re never part of what you share.";
    SYS_FAN = "风扇转速", "Fan speed";
    SYS_GPU_MEMORY_CLOCK = "显存频率", "GPU memory clock";
    SYS_PAGEFILE = "分页文件 {}", "Page file {}";
    SYS_PAGES = "已用 {} / 共 {} · 峰值 {}", "{} used of {} · peak {}";
    SYS_NO_PAGES = "未启用分页文件", "No page file";
    SYS_PROCESSES = "进程、线程与句柄", "Processes, threads, and handles";
    SYS_COUNTS = "{} 个进程 · {} 个线程 · {} 个句柄", "{} [process|processes] · {} [thread|threads] · {} [handle|handles]";
    SYS_KERNEL = "内核", "Kernel";
    SYS_BUILD_LAB = "构建分支", "Build branch";
    SYS_RADIO_LINK = "中心频率 {} MHz · 带宽 {} MHz · {} dBm", "Center frequency {} MHz · width {} MHz · {} dBm";
    SYS_CONSOLE_FONT = "控制台字体", "Console font";
    SYS_CONSOLE_SIZE = "控制台尺寸", "Console size";
    SYS_CONSOLE_COLOR = "控制台颜色", "Console colors";
    SYS_CONSOLE_PALETTE = "前景色 {} · 背景色 {}", "Text {} · background {}";
    SYS_KERNEL_MEM = "内核内存", "Kernel memory";
    SYS_POOL = "分页池 {} · 非分页池 {}", "Paged pool {} · nonpaged pool {}";
    SYS_CACHE_MEM = "系统缓存", "System cache";
    SYS_PLAN = "电源计划", "Power plan";
    SYS_SAVER = "节能模式", "Energy saver";
    SYS_DESIGN = "电池设计容量", "Battery design capacity";
    SYS_FULL = "充满容量", "Full charge capacity";
    SYS_LEFT = "剩余容量", "Remaining capacity";
    SYS_BAT_HEALTH = "电池健康度", "Battery health";
    SYS_BAT_RATE = "充放电功率", "Charge or discharge rate";
    SYS_PCIE = "当前链路", "Current link";
    SYS_PCIE_MAX = "最高链路", "Maximum link";
    SYS_NPU = "计算加速器 / NPU", "Compute accelerator / NPU";
    SYS_DEVICE_DRIVER = "驱动 {}", "Driver {}";
    SYS_BRIGHT = "亮度", "Brightness";
    SYS_BRIGHT_MISSING = "显示器未提供亮度读数", "The display doesn’t report its brightness";
    SYS_RADIO = "蓝牙适配器", "Bluetooth adapter";
    SYS_DESKTOP_SHELL = "桌面外壳", "Desktop shell";
    SYS_SHELL = "命令解释器", "Command interpreter";
    SYS_EDITOR = "编辑器关联", "Text file editor";
    SYS_TERMINAL = "终端", "Terminal";
    SYS_FONT = "图标字体", "Icon font";
    SYS_CURSOR = "鼠标指针", "Pointer scheme";
    SYS_ICONS = "图标间距", "Icon spacing";
    SYS_APP_PACKAGES = "应用包", "App packages";
    SYS_DEFAULT = "系统默认", "System default";
    SYS_VIDEO_DEC = "视频解码器", "Video decoders";
    SYS_VIDEO_ENC = "视频编码器", "Video encoders";
    SYS_AUDIO_DEC = "音频解码器", "Audio decoders";
    SYS_AUDIO_ENC = "音频编码器", "Audio encoders";
    SYS_API_NOTE = "只列出系统登记的驱动和编解码器，不加载它们，也不测试硬件加速。", "Lists the drivers and codecs registered with Windows. They aren’t loaded, and hardware acceleration isn’t tested.";
    SYS_WALLPAPER = "桌布", "Wallpaper";
    SYS_USER = "当前账号", "Current account";
    SYS_HOST = "计算机名", "PC name";
    SYS_SESSION = "会话 {} · {}", "Session {} · {}";
    SYS_PLAYER = "播放器", "Player";
    SYS_TRACK = "当前媒体", "Now playing";
    SYS_ARTIST = "艺术家", "Artist";
    SYS_ALBUM = "专辑", "Album";
    SYS_NO_MEDIA = "没有可读取的媒体会话", "No media session to read";
    SYS_GATEWAY = "默认网关", "Default gateway";
    SYS_OTHER = "其他", "Other";
    SYS_SWAP = "分页文件", "Page file";
    SYS_RUNNING = "正在播放", "Playing";
    SYS_PAUSED = "已暂停", "Paused";
    SYS_MEDIA_STATE = "播放状态", "Playback";
    SYS_REFRESH = "重新读取", "Refresh";
    SYS_GROUPS = "查看分类", "Categories";
    SYS_PICK = "至少打开一项", "Turn on at least one";
    SYS_OS_EDITION = "系统版本", "Edition";
    SYS_INSTALL = "当前版本安装时间", "This version installed on";
    SYS_BOOT = "启动方式", "Boot mode";
    SYS_SECURE = "安全启动", "Secure Boot";
    SYS_TPM = "安全处理器", "Security processor";
    SYS_LANG = "区域格式", "Regional format";
    SYS_LANGUAGE = "显示语言", "Display language";
    SYS_APPS = "应用主题", "App theme";
    SYS_TASKBAR = "任务栏主题", "Taskbar theme";
    SYS_CONTRAST = "对比度主题", "Contrast theme";
    SYS_TEXT = "文字大小", "Text size";
    SYS_BATTERY_TIME = "预计续航", "Battery time remaining";
    SYS_REMAINING = "{} 小时 {} 分钟", "{} hr {} min";
    SYS_ISA = "可用指令集", "Instruction sets";
    SYS_VIRTUALIZATION = "固件虚拟化", "Firmware virtualization";
    SYS_ZONE = "时区", "Time zone";
    SYS_MODEL = "整机型号", "PC model";
    SYS_MAKER = "主板厂商", "Motherboard maker";
    SYS_BIOS_VENDOR = "固件厂商", "Firmware maker";
    SYS_BIOS_DATE = "固件日期", "Firmware date";
    SYS_TYPE = "机箱类型", "Chassis type";
    SYS_PORTABLE = "便携式电脑", "Laptop";
    SYS_DESKTOP = "台式电脑", "Desktop";
    SYS_SERVER = "服务器", "Server";
    SYS_POWER = "电源", "Power";
    SYS_AC = "交流电", "Plugged in";
    SYS_DC = "电池供电", "On battery";
    SYS_CACHE = "L{} 缓存", "L{} cache";
    SYS_HYBRID = "{} 性能核 + {} 能效核 · {} 线程", "{} performance + {} efficiency cores · {} [thread|threads]";
    SYS_CORES = "核心布局", "Core layout";
    SYS_CLOCK = "当前频率", "Current speed";
    SYS_BASE = "标称频率", "Base speed";
    SYS_SLOTS = "内存插槽", "Memory slots";
    SYS_POPULATED = "已用 {} / {}", "{} of {} used";
    SYS_INSTALLED = "已安装内存", "Installed memory";
    SYS_USABLE = "系统可用总量", "Usable by Windows";
    SYS_VRAM = "显存", "GPU memory";
    SYS_INTEGRATED = "集成显卡", "Integrated GPU";
    SYS_DISCRETE = "独立显卡", "Dedicated GPU";
    SYS_DRIVER = "驱动版本", "Driver version";
    SYS_SENSORS = "传感器", "Sensors";
    SYS_HOT = "温度上限", "Temperature limit";
    SYS_MAX_CLOCK = "频率上限", "Maximum clock";
    SYS_WARNING = "警告温度", "Warning temperature";
    SYS_POWER_SHARE = "功耗占上限", "Share of power limit";
    SYS_MONITOR = "显示器 {}", "Display {}";
    SYS_LINK = "接口", "Connection";
    SYS_SIZE = "屏幕尺寸", "Display size";
    SYS_INCH = "{} 英寸 · {} × {} cm", "{} in · {} × {} cm";
    SYS_DEPTH = "每通道色深", "Color depth per channel";
    SYS_SCALE = "缩放比例", "Scale";
    SYS_UNSUPPORTED = "不支持", "Not supported";
    SYS_DRIVE = "磁盘 {}", "Disk {}";
    SYS_FREE = "{} 可用 / 共 {}", "{} free of {}";
    SYS_ADAPTER = "网卡", "Network adapter";
    SYS_INACTIVE = "没有连接的网卡", "Adapters without a connection";
    SYS_LINK_SPEED = "协商速率", "Link speed";
    SYS_DUPLEX = "下行 {} · 上行 {}", "Receive {} · send {}";
    SYS_WIFI = "{} · 信号质量 {}%", "{} · signal quality {}%";
    SYS_AUDIO_OUT = "播放设备", "Output devices";
    SYS_AUDIO_IN = "录音设备", "Input devices";
    SYS_SOUND = "声卡", "Sound cards";
    SYS_MOUSE = "鼠标", "Mice";
    SYS_KEYBOARD = "键盘", "Keyboards";
    SYS_BLUETOOTH = "蓝牙", "Bluetooth";
    SYS_CAMERA = "摄像头", "Cameras";
    SYS_PAD = "游戏控制器", "Game controllers";
    SYS_PRINTER = "打印机", "Printers";
    SYS_USB = "USB 设备", "USB devices";
    SYS_MULTIPLE = "{} × {}", "{} × {}";
    SYS_PERIPHERAL_NOTE = "列出 Windows 当前识别的设备。同一设备可能有多个接口，蓝牙列表也可能包含已配对的设备。", "Lists the devices Windows recognizes now. One device may have several interfaces, and the Bluetooth list may include devices that are only paired.";
    OVERVIEW_UP_TODAY = "已运行 {} 小时 {} 分钟", "Up for {} [hour|hours] {} [minute|minutes]";
    SYS_ONLY_HERE = "只在这里显示", "Shown only here";
    SYS_COLLECTING = "正在收集配置…", "Collecting specs…";
    SYS_COPY_MD = "复制 Markdown", "Copy Markdown";
    SYS_COPY_PAGE = "复制这一页", "Copy This Page";
    SYS_PREVIEW = "将会共享的内容", "What will be shared";
    SYS_MORE_LINES = "后面还有 {} 行，会一起复制。", "{} more [line|lines] will be copied too.";
    SYS_LINES = "{} 行 · {}", "{} [line|lines] · {}";
    SYS_ALL = "全选", "Select All";
    SYS_NONE = "全不选", "Deselect All";
    SYS_SHOW_ALL = "显示全部 {} 项", "Show All {}";
    SYS_COMMA = "，", ", ";
    SYS_MD_TITLE = "电脑配置", "PC specs";
    SYS_MD_NOTE = "由系统监控于 {} 生成。读数是那一刻的数值；“无法取得”表示读不到，不是 0。账号、计算机名、IP 等个人信息已去除或换成代称。", "Made with System Monitor on {}. Readings are from that moment. “Unavailable” means a value couldn’t be read, not that it’s 0. Accounts, the PC name, IP addresses, and other personal details are left out or replaced.";
    SYS_MD_ITEM = "- {}：{}", "- {}: {}";
    SYS_PROGRAMS = "已安装的程序", "Installed Apps";
    SYS_DRIVERS = "驱动程序", "Drivers";
    SYS_NOW_RUNNING = "启动项、服务与进程", "Startup Apps, Services & Processes";
    SYS_NOW = "现在", "Now";
    SYS_FACTS = "规格", "Specifications";
    SYS_LIMITS = "上限与接口", "Limits and link";
    SYS_DRIVER_GROUP = "驱动程序", "Driver";
    SYS_SPACE = "容量", "Capacity";
    SYS_LOOKS = "外观", "Appearance";
    SYS_SAFETY = "安全", "Security";
    SYS_FEATURES = "Windows 功能", "Windows features";
    SYS_RELEASE = "版本", "Version";
    SYS_BUILD = "内部版本", "Build";
    SYS_BITS = "系统类型", "System type";
    SYS_PRO = "专业版", "Pro";
    SYS_HOME = "家庭版", "Home";
    SYS_ENTERPRISE = "企业版", "Enterprise";
    SYS_EDUCATION = "教育版", "Education";
    SYS_WORKSTATION = "专业工作站版", "Pro for Workstations";
    SYS_TWO_KINDS = "{} 性能核 + {} 能效核", "{} performance + {} efficiency cores";
    SYS_FAST_CORES = "{} 个性能核", "{} performance [core|cores]";
    SYS_SAVING_CORES = "{} 个能效核", "{} efficiency [core|cores]";
    SYS_USED_NOW = "现在使用 {}", "{} in use now";
    SYS_USED = "已用 {}", "{} used";
    SYS_AVAILABLE = "可用 {}", "{} available";
    SYS_LEFT_OVER = "剩 {}", "{} left";
    SYS_ALSO = "另有 {}", "Also {}";
    SYS_AND_MORE = "{} · 另有 {} 台", "{} · {} more";
    SYS_SCREENS = "{} 台显示器", "{} [display|displays]";
    SYS_INCHES = "英寸", "in";
    SYS_RESOLUTION = "分辨率", "Resolution";
    SYS_RATE = "刷新率", "Refresh rate";
    SYS_NATIVE = "原生分辨率", "Native resolution";
    SYS_MADE_IN = "制造年份", "Year made";
    SYS_TURNED = "旋转", "Rotation";
    SYS_DISKS = "{} 块磁盘", "{} [disk|disks]";
    SYS_DISKS_SOME = "仅计入 {} 块，共 {} 块", "Only {} of {} [disk|disks] counted";
    SYS_DISKS_ALIKE = "{} 块 {} {}", "{} [disk|disks] · {} {}";
    SYS_FIRMWARE = "固件版本", "Firmware version";
    SYS_STICKS = "{} 条", "{} [module|modules]";
    SYS_SLOT = "插槽 {}", "Slot {}";
    SYS_SLOT_FREE = "空闲", "Empty";
    SYS_SLOT_USED = "已使用", "In use";
    SYS_CARD_SLOTS = "扩展插槽", "Expansion slots";
    SYS_CAPACITY = "容量", "Capacity";
    SYS_KIND = "类型", "Type";
    SYS_MADE_BY = "厂商", "Maker";
    SYS_PART = "型号", "Model";
    SYS_RATED = "标称速率", "Rated speed";
    SYS_SET = "目前速率", "Current speed";
    SYS_RANKS = "Rank 数", "Ranks";
    SYS_VOLTS = "电压", "Voltage";
    SYS_MOST_RAM = "主板最多支持", "Maximum the motherboard supports";
    SYS_SLOW_RAM = "内存条按 {} MT/s 销售，目前运行在 {} MT/s。通常在 BIOS 里打开 XMP 或 EXPO 后才会用到标称速率。", "Your memory is sold as {} MT/s but is running at {} MT/s. It usually needs XMP or EXPO turned on in the BIOS to reach its rated speed.";
    SYS_SOCKET = "插槽", "Socket";
    SYS_CPU_ID = "标识", "Identifier";
    SYS_MICROCODE = "微码版本", "Microcode version";
    SYS_DRIVER_DAY = "驱动日期", "Driver date";
    SYS_ENGINE_DRAW = "3D", "3D";
    SYS_ENGINE_COPY = "复制", "Copy";
    SYS_ENGINE_ENCODE = "视频编码", "Video encode";
    SYS_ENGINE_DECODE = "视频解码", "Video decode";
    SYS_ENGINE_OTHER = "其他引擎", "Other engines";
    SYS_BOARD_VERSION = "主板版本", "Motherboard version";
    SYS_BIOS_VERSION = "BIOS 版本", "BIOS version";
    SYS_SECURE_ON = "安全启动已开启", "Secure Boot is on";
    SYS_SECURE_OFF = "安全启动已关闭", "Secure Boot is off";
    SYS_VBS = "基于虚拟化的安全性", "Virtualization-based security";
    SYS_HVCI = "内存完整性", "Memory integrity";
    SYS_UAC = "用户账户控制", "User Account Control";
    SYS_HAGS = "硬件加速 GPU 计划", "Hardware-accelerated GPU scheduling";
    SYS_GAME_MODE = "游戏模式", "Game Mode";
    SYS_FAST_START = "快速启动", "Fast startup";
    SYS_LONG_PATHS = "长路径", "Long paths";
    SYS_DEVELOPER = "开发人员模式", "Developer Mode";
    SYS_REMOTE = "远程桌面", "Remote Desktop";
    SYS_PROXY = "系统代理", "System proxy";
    SYS_RESTART = "等待重新启动", "Restart pending";
    SYS_YES = "是", "Yes";
    SYS_NO = "否", "No";
    SYS_WIRED = "有线网络", "Wired";
    SYS_WIRELESS = "无线网络", "Wireless";
    SYS_NO_LINK = "没有连接", "Not connected";
    SYS_LINKED = "已连接", "Connected";
    SYS_TOOLS = "运行环境与开发工具", "Runtimes and developer tools";
    SYS_DESK = "桌面与控制台", "Desktop and console";
    SYS_DESKTOP_PROGRAMS = "桌面程序", "Desktop apps";
    SYS_PROGRAMS_ARE = "{} 个桌面程序 · {} 个应用包", "{} desktop [app|apps] · {} app [package|packages]";
    SYS_DRIVERS_ARE = "{} 个来自其他厂商 · {} 个设备使用 Windows 自带的驱动", "{} from other companies · {} [device uses|devices use] drivers included with Windows";
    SYS_OTHER_DRIVERS = "其他厂商的驱动", "Drivers from other companies";
    SYS_PROBLEMS = "设备状态", "Device status";
    SYS_NO_PROBLEMS = "没有发现有问题的设备", "No devices with problems found";
    SYS_PROBLEM = "不能正常工作", "Not working properly";
    SYS_PROBLEM_DRIVER = "没有装好驱动", "Driver not installed correctly";
    SYS_PROBLEM_STOPPED = "设备报告了问题，已停止", "Stopped after reporting a problem";
    SYS_PROBLEM_OFF = "已停用", "Turned off";
    SYS_UNKNOWN_DEVICE = "未知设备", "Unknown device";
    SYS_CODE = "代码 {}", "Code {}";
    SYS_NAME = "名称", "Name";
    SYS_OWN_NAME = "服务名", "Service name";
    SYS_VERSION = "版本", "Version";
    SYS_PUBLISHER = "发布者", "Publisher";
    SYS_INSTALLED_ON = "安装日期", "Installed on";
    SYS_DEVICE = "设备", "Device";
    SYS_CLASS = "类别", "Class";
    SYS_DAY = "日期", "Date";
    SYS_WHEN = "最近一次", "Most recent";
    SYS_WHAT = "情况", "What happened";
    SYS_TIMES = "次数", "Times";
    SYS_LATELY = "最近 30 天", "Last 30 days";
    SYS_NOTHING_LATELY = "没有记录", "Nothing recorded";
    SYS_WINDOWS_LATELY = "最近 30 天的系统问题", "System problems in the last 30 days";
    SYS_PROGRAMS_LATELY = "最近 30 天的程序问题", "App problems in the last 30 days";
    SYS_BLUE_SCREEN = "蓝屏，代码 {}", "Blue screen, code {}";
    SYS_CUT_OFF = "没有正常关机就重新启动（断电、死机或长按电源键）", "Restarted without shutting down properly (power loss, freeze, or power button held down)";
    SYS_WHEA = "硬件错误（WHEA 事件 {}）", "Hardware error (WHEA event {})";
    SYS_DISK_ERROR = "磁盘读写错误（事件 {}）", "Disk read or write error (event {})";
    SYS_HUNG = "{} 没有响应", "{} stopped responding";
    SYS_CRASHED = "{} 崩溃，模块 {}，代码 {}", "{} crashed in module {}, code {}";
    SYS_OTHER_SENSORS = "其他传感器", "Other sensors";
    SYS_FOR = "范围", "Applies to";
    SYS_FILE = "程序文件", "App file";
    SYS_START = "启动方式", "Startup type";
    SYS_SERVICES_ARE = "服务（运行中或自动启动，另有 {} 个没有运行）", "Services (running or automatic, {} others not running)";
    SYS_PROGRAM = "程序", "App";
    SYS_COUNT = "进程数", "Processes";
    SYS_BUSY = "占用最多的程序", "Apps using the most";
    SYS_NOT_READ = "这次没有读取，从“共享配置”复制就会包含", "Not read this time. Copy from Share Specs to include them";
    SYS_BUSIEST = "占用最多的程序（共 {} 个进程）", "Apps using the most ({} [process|processes] in all)";
    NOTICES = "提醒", "Notices";

    // Buttons.
    CANCEL = "取消", "Cancel";
    DISMISS = "知道了", "Dismiss";
    CLOSE = "关闭", "Close";
    MINIMIZE = "最小化", "Minimize";
    MAXIMIZE = "最大化", "Maximize";
    AS_BEFORE = "向下还原", "Restore Down";
    RETRY = "重试", "Try Again";
    BACK = "返回", "Back";
    COPY = "复制", "Copy";
    LOADING = "正在载入…", "Loading…";
    UNAVAILABLE = "无法取得", "Unavailable";
    UNAVAILABLE_WHY = "无法取得：{}", "Unavailable ({})";
    READING = "读取中", "Reading…";
    NOT_READ = "未读取", "Not read";
    NOT_READ_WHY = "未读取：{}", "Not read ({})";

    // Why a value cannot be had, and no other reasons than these (SM-REQ-323).
    NO_ANSWER = "没有回应", "no response";
    LACK_ADMINISTRATOR = "需要管理员身份", "needs administrator rights";
    LACK_DENIED = "Windows 拒绝", "denied by Windows";
    LACK_ASLEEP = "设备休眠中", "the device is asleep";
    LACK_SLEEP_UNKNOWN = "无法确认设备是否休眠", "can’t tell if the device is asleep";
    LACK_UNUSED = "现在没有程序在用它，为了不妨碍它休眠，没有读取", "no app is using it, so it was left alone to let it sleep";
    LACK_NOT_PROVIDED = "这台电脑不提供", "not provided by this PC";
    LACK_NOT_INSTALLED = "没有安装，可以在设置里安装", "not installed, but you can install it in Settings";
    LACK_WITHHELD = "里面可能有密码，所以不读取别的账号和管理员程序的", "it may contain passwords, so it isn’t read for other accounts or administrator apps";
    LACK_UNREASONABLE = "读到的数据不合理", "the reading isn’t plausible";
    LACK_UNKNOWN = "原因不明", "unknown reason";
    LEFT_NETWORK = "文件在网络位置", "the file is in a network location";
    LEFT_NOT_HERE = "文件内容还没有下载到这台电脑", "the file isn’t downloaded to this PC yet";

    // Text of others: names, paths, titles.
    BLANK = "（空白）", "(blank)";
    CUT = "已截短", "Shortened";
    MARK = "记号", "hidden character";
    PLAIN = "原文", "Original text";
    /// Said before a text that could be taken for one of this program's own.
    OUTSIDE_PLAIN = "原文：{}", "Original text: {}";
    OUTSIDE_MARKED = "含 {} 个记号：{}", "{} hidden [character|characters]: {}";
    OUTSIDE_MARKED_AT = "含 {} 个记号，是第 {} 个字：{}", "{} hidden [character|characters], at position {}: {}";
    OUTSIDE_CUT = "{}，已截短", "{} (Shortened)";

    // What the values are.
    PROCESSOR_WHAT = "整台电脑的所有逻辑处理器全部用满是 100%。", "100% means every logical processor in the PC is fully used.";
    PRIVATE = "专用工作集", "Private working set";
    PRIVATE_WHAT = "只属于这个进程的实体内存。各进程相加不等于整机使用中的内存。", "Physical memory that belongs to this process alone. Adding up all processes doesn’t give the memory in use on the whole PC.";
    MOVED = "读写", "I/O";
    MOVED_WHAT = "包含文件、网络和设备，不能和磁盘的速率比较或相加。Windows 不会把所有网络收发都计入，所以网络的部分可能偏低。", "Covers files, network, and devices, so it can’t be compared with or added to disk speeds. Windows doesn’t count all network traffic, so that part may read low.";
    CLAIMS_WHAT = "说明、公司和版本是文件自己写的，没有经过验证；内容来自目前位于这个路径的文件。", "The description, company, and version are what the file says about itself, and haven’t been verified. They come from the file that’s at this path now.";
    COMMAND_WHAT = "这是读取时 Windows 回报的内容。进程可以修改自己的命令行，不能当成启动时的证据。", "This is what Windows reported when it was read. A process can change its own command line, so it doesn’t prove how the process was started.";
    NO_PARENT = "父进程已结束或无法确认", "The parent process has ended or can’t be identified";
    YES = "是", "Yes";
    NO = "不是", "No";
    UNSURE = "无法确认", "Can’t tell";
    MISSING = "有 {} 项没有计入", "{} [item|items] not counted";
    /// The same where there is little room; all of it is said for the pointer and by a screen reader.
    MISSING_SHORT = "缺 {}", "{} missing";
    CARDS_MISSING = "有 {} 张显卡没有计入", "{} [GPU|GPUs] not counted";
    NO_BATTERY = "没有检测到电池", "No battery detected";
    NO_CARD = "没有检测到显卡", "No GPU detected";
    NO_NETWORK = "没有检测到已连接的网络接口", "No connected network interface detected";
    NO_DISK = "没有检测到磁盘", "No disk detected";

    // The processes.
    OF_NAME = "名称", "Name";
    OF_PID = "进程编号", "PID";
    OF_PID_SHORT = "编号", "PID";
    OF_PROCESSOR = "处理器", "CPU";
    OF_PRIVATE = "内存（专用工作集）", "Memory (private working set)";
    OF_CARDS = "显卡", "GPU";
    OF_CARDS_WHAT = "最忙的一张显卡里，最忙的一个引擎用了多少。", "How much of its busiest engine is used, on the busiest GPU.";
    OF_TRAFFIC = "网络", "Network";
    OF_TRAFFIC_WHAT = "上传加下载。用管理员身份读取时，按每次收发的字节数加总。没有管理员身份时由 Windows 的统计估算，可能偏低，经过 VPN 和只用 UDP 的程序不一定都算得到。", "Upload plus download. When reading as administrator, it’s the total of the bytes in each send and receive. Otherwise it’s estimated from Windows statistics, which may read low and don’t always count traffic over a VPN or from apps that use only UDP.";
    OF_VIDEO = "显存", "GPU memory";
    OF_VIDEO_WHAT = "独立显卡上的专用显存。没有独立显卡时，是内置显卡使用的全部内存。", "Dedicated memory on the discrete GPU. Without a discrete GPU, it’s all the memory the integrated GPU uses.";
    OF_ENGINE = "GPU 引擎", "GPU engine";
    OF_ENGINE_WHAT = "用得最多的是哪一张显卡的哪一个引擎，例如 3D 或视频解码。", "The GPU and engine it uses most, such as 3D or Video Decode.";
    OF_CARD_0 = "GPU 0", "GPU 0";
    OF_CARD_1 = "GPU 1", "GPU 1";
    OF_CARD_2 = "GPU 2", "GPU 2";
    OF_CARD_3 = "GPU 3", "GPU 3";
    OF_BORROWED = "共享显存", "Shared GPU memory";
    OF_BORROWED_WHAT = "显卡向电脑借用的内存，所有显卡加在一起。", "Memory that GPUs borrow from the PC, added up for all GPUs.";
    OF_CREATED = "建立时间", "Created";
    OF_PARENT = "父进程", "Parent process";
    OF_PATH = "路径", "Path";
    OF_ACCOUNT = "账号", "Account";
    OF_INTEGRITY = "完整性等级", "Integrity level";
    OF_TITLE = "窗口标题", "Window title";
    OF_THREADS = "线程数", "Threads";
    OF_DESCRIPTION = "文件说明", "File description";
    OF_COMPANY = "公司", "Company";
    OF_CRITICAL = "系统关键进程", "Critical system process";
    OF_COMMAND = "命令行", "Command line";
    INTEGRITY_UNTRUSTED = "不受信任", "Untrusted";
    INTEGRITY_LOW = "低", "Low";
    INTEGRITY_MEDIUM = "中", "Medium";
    INTEGRITY_HIGH = "高", "High";
    INTEGRITY_SYSTEM = "系统", "System";
    INTEGRITY_PROTECTED = "受保护", "Protected";
    READING_WHY = "读取中：正在等待数据", "Reading (waiting for data)";
    ENDED = "已结束", "Ended";
    NOT_OF_GROUPS = "不适用", "Not applicable";
    /// Behind a name.
    NUMBER_IS = "（{}）", " ({})";
    BESIDE = "（{}）", " ({})";
    MEMBERS = "{} 个进程", "{} [process|processes]";
    HIGHEST = "最高 ", "Max ";
    /// A card by its number, as Windows' own task manager has it.
    CARD_NUMBER = "GPU {}", "GPU {}";
    SPACED = " {}", " {}";
    ON_CARD = "{} · {}", "{} · {}";
    ENGINE_DRAW = "3D", "3D";
    ENGINE_COPY = "复制", "Copy";
    ENGINE_ENCODE = "视频编码", "Video Encode";
    ENGINE_DECODE = "视频解码", "Video Decode";
    ENGINE_OTHER = "其他", "Other";
    ENGINE_NONE = "没有使用", "Not in use";
    /// In the clipboard, for what is the person's own.
    INSTEAD_COMPUTER = "<电脑名称>", "<PC name>";
    INSTEAD_ACCOUNT = "<账号名称>", "<account name>";
    INSTEAD_ADDRESS = "<IP 地址>", "<IP address>";
    INSTEAD_FOLDER = "<用户文件夹>", "<user folder>";

    // The page of processes.
    PROCESSES = "进程", "Processes";
    SEARCH = "搜索名称、路径、窗口标题、文件说明、公司，或完整的进程编号；最多 256 个字", "Search names, paths, window titles, file descriptions, and companies, or enter a full PID. Up to 256 characters";
    SEARCH_LENGTH = "{}/256", "{}/256";
    SEARCH_CLEAR = "清除搜索", "Clear Search";
    SEARCH_COMMANDS = "同时搜索命令行", "Also search command lines";
    SEARCH_TOO_LONG = "没有套用：搜索文字最多 256 个字，这次会有 {} 个。原来的文字没有改变。", "Not applied. A search can have up to 256 characters, and this would make {}. Your text is unchanged.";
    SEARCH_LINE_END = "粘贴的文字结尾有一个换行，已经去掉。", "The pasted text ended with a line break, which was removed.";
    COUNT_ALL = "共 {} 个进程", "{} [process|processes]";
    COUNT_FOUND = "符合 {} 个，共 {} 个进程", "{} of {} [process|processes]";
    NONE_FOUND = "没有符合搜索的进程", "No matching processes";
    OPEN_ALL = "全部展开", "Expand All";
    CLOSE_ALL = "全部收合", "Collapse All";
    OPEN = "展开", "Expand";
    CLOSE_UP = "收合", "Collapse";
    CHOOSE_COLUMNS = "栏位…", "Columns…";
    PAUSE = "暂停更新", "Pause Updates";
    GO_ON = "继续更新", "Resume Updates";
    PAUSED = "已暂停，数据时间 {}", "Paused, data from {}";
    GROUPS_WHAT = "分组只看路径是否相同，不代表已确认来源", "Processes are grouped only because their paths match. That doesn’t confirm where they come from";
    /// Behind a number.
    OUT_OF = "/ {}", "/ {}";
    UNIT_OUT_OF = "{} / {}", "{} / {}";
    CARD_BUILT_IN = "内显", "Integrated";
    CARD_SEPARATE = "独显", "Discrete";
    CARD_HAS = "显存 {} / {}", "VRAM {} / {}";
    TILE_WHAT = "按下后，{}用得最多的排在最前面", "Puts the processes that use the most at the top: {}";
    MORE = "更多", "More";
    LOOK = "看它的详细资料", "Show Details";
    LOOK_NOT = "收起详细资料", "Hide Details";
    LOOK_IN_GROUP = "分组里用处理器最多的是 {}，显示的是它的资料", "Showing {}, which uses the most CPU in this group";
    TITLE_WHAT = "前面是文件自己写的说明，没有经过验证；后面是文件的名称。", "First comes the description the file gives itself, which hasn’t been verified, then the file’s name.";
    END_SHORT = "结束", "End";
    STARTUP_SEARCH_SHORT = "搜索启动项", "Search startup apps";
    SERVICES_SEARCH_SHORT = "搜索服务", "Search services";
    LINKS_SEARCH_SHORT = "搜索连接", "Search connections";
    SEARCH_SHORT = "搜索程序", "Search processes";
    NUMBERS_WHAT = "这些数字怎么算的", "About these numbers";
    COLUMNS_USUAL = "常用", "Common";
    COLUMNS_CARDS = "显卡", "GPU";
    COLUMNS_MORE = "更多", "More";
    COLUMNS_BACK = "恢复默认栏位和栏宽", "Restore Default Columns and Widths";
    COLUMN_ABOUT = "大约", "Estimate";
    REFUSED = "有 {} 个进程的部分数据需要管理员身份", "Some data of {} [process|processes] needs administrator rights";
    REFUSED_WHY = "为什么", "Why?";
    IS_CHOSEN = "已选取：{}", "Selected: {}";
    MISSING_WHY = "缺值原因：{}", "Missing values: {}";
    SORTED_FALLING = "{}，目前依这一栏由大到小", "{}, sorted in descending order";
    SORTED_RISING = "{}，目前依这一栏由小到大", "{}, sorted in ascending order";
    FOUND_BY_COMMAND = "命令行符合", "Command line matches";
    FOUND_BELOW = "本身不符合", "Not a match itself";
    FOUND_MEMBERS = "{} 个符合，合计含全部成员", "{} [match|matches], totals include the whole group";
    LEVEL_IS = "第 {} 层", "level {}";
    NOW_AT = "现在第 {} 行，共 {} 行", "now row {} of {}";
    AND = "，", ", ";
    /// Between a name and what became of it, and between that and why.
    SAYS = "，", ": ";
    BECAUSE = "，", ". ";
    /// A column and what is in it, as they are said.
    IS = "{}：{}", "{}: {}";
    NOT_CHOSEN_UNSURE = "不能选取：读不到这个进程的建立时间，无法确认它是哪一个", "Can’t select it. Its creation time can’t be read, so there’s no telling which process it is";
    NOT_CHOSEN_ENDED = "不能选取：这个进程已经结束", "Can’t select it. This process has ended";
    NOT_CHOSEN_UNSEEN = "不能选取：它已经不符合搜索", "Can’t select it. It no longer matches your search";
    NOTHING_CHOSEN = "还没有选取进程", "No process selected";
    LOST_ENDED = "选取的进程已结束：{}", "The selected process ended: {}";
    LOST_UNSURE = "无法再确认选取的进程，已取消选取：{}", "The selected process can’t be identified any more, so it’s no longer selected: {}";
    FILTERED_BY = "{}；筛选：{}", "{}. Filter: {}";
    LOST_UNSEEN = "选取的项目不符合搜索，已取消选取：{}", "The selected item doesn’t match your search, so it’s no longer selected: {}";
    LOST_UNGROUPED = "选取的分组已不再显示，已取消选取：{}", "The selected group isn’t shown any more, so it’s no longer selected: {}";

    MENU = "操作", "Actions";
    DETAILS = "详细资料", "Details";
    COPY_ROW = "复制这一行", "Copy Row";
    COPY_CELL = "复制“{}”", "Copy “{}”";
    COPIED = "已复制", "Copied";
    COPIED_REPLACED = "，其中 {} 处换成了代称", ", with {} [detail|details] replaced by placeholders";
    COPIED_WITHOUT = "，没有复制这些栏位：{}", ", without these columns: {}";
    NOT_COPIED = "没有复制：剪贴板正被其他程序使用，请再试一次", "Not copied. Another app is using the clipboard. Try again";
    NOT_COPIED_NAMES = "没有复制：无法取得这台电脑和账号的名称，不能确认内容里有没有它们", "Not copied. The names of this PC and account can’t be read, so there’s no telling whether the text contains them";
    NOT_COPIED_PRIVATE = "没有复制：“{}”可能含有个人信息，一般复制不包含它", "Not copied. “{}” may contain personal information, so a normal copy leaves it out";
    NOT_COPIED_COMMAND = "没有复制：命令行可能含有密码。需要时，请使用详细资料里的“复制命令行”", "Not copied. A command line may contain passwords. If you need it, use “Copy Command Line” in the details";
    COPY_FIELD = "复制这一项", "Copy Item";
    COPY_COMMAND = "复制命令行", "Copy Command Line";
    COPY_COMMAND_NOT = "不能复制命令行：{}", "Can’t copy the command line: {}";
    COPY_COMMAND_NOTHING = "内容是空白", "It’s blank";
    COMMAND_COPIED = "命令行已复制，可能含有密码，请留意粘贴的位置。它不会进入剪贴板历史记录，也不会同步到其他设备", "Command line copied. It may contain passwords, so be careful where you paste it. It’s kept out of clipboard history and doesn’t sync to other devices";
    COPY_COMMAND_ASK = "复制 {} 的命令行？", "Copy the command line of {}?";
    COPY_COMMAND_MARKS = "内容含有 {} 个换行或其他看不见的字符。粘贴到命令窗口时，可能立刻执行，或看起来和实际不同。", "It contains {} [line break or other hidden character|line breaks or other hidden characters]. Pasted into a command window, it may run right away or look different from what it is.";
    COPY_COMMAND_ZERO = "其中有 U+0000，剪贴板遇到它就会中断，所以不能复制原始内容。", "It contains U+0000, which cuts off anything on the clipboard, so the original can’t be copied.";
    COPY_COMMAND_CUT = "命令行已截短，只能复制保留下来的部分。", "The command line was shortened. Only the part that was kept can be copied.";
    COPY_MARKED = "复制加上记号的文字", "Copy with Marks";
    COPY_ORIGINAL = "复制原始内容", "Copy Original";
    COPY_KEPT = "复制保留的部分", "Copy What Was Kept";

    NOT_RUNNING = "没有执行", "Not running";
    NO_PROCESS = "没有所属进程", "No process";
    UNSURE_PROCESS = "无法确认进程", "Unidentified process";
    OF_HOST = "进程名称", "Process name";
    RAW_VALUE = "原始数值 {}", "raw value {}";
    DOUBT_CHANGING = "无法确认进程：服务的状态正在改变，Windows 这时不保证进程编号有效", "Can’t identify the process. The service is changing state, and Windows doesn’t guarantee the PID while it does";
    DOUBT_GONE = "无法确认进程：没有使用这个编号的进程，原本的进程可能已经结束", "Can’t identify the process. Nothing has this PID, so the original process may have ended";
    DOUBT_LATER = "无法确认进程：现在使用这个编号的进程，比这个连接项目更晚开始", "Can’t identify the process. The one that has this PID now started after the connection did";
    DOUBT_ANOTHER = "无法确认进程：原本的进程已经结束，这个编号换给了别的进程", "Can’t identify the process. The original one ended, and its PID went to another process";
    DOUBT_UNREAD = "无法确认进程：读不到进程或连接项目的开始时间", "Can’t identify the process. The start time of the process or the connection can’t be read";

    SERVICES = "服务", "Services";
    SERVICES_SEARCH = "搜索名称、说明、执行文件路径、进程名称或进程编号；最多 256 个字", "Search names, descriptions, executable paths, process names, or PIDs. Up to 256 characters";
    SERVICES_COUNT = "共 {} 个服务", "{} [service|services]";
    SERVICES_FOUND = "符合 {} 个，共 {} 个服务", "{} of {} [service|services]";
    SERVICES_NONE = "Windows 没有回报任何服务", "Windows didn’t report any services";
    SERVICES_NONE_READ = "没有读到任何服务，原因在下面", "No services could be read. The reason is below";
    SERVICES_NONE_FOUND = "没有符合条件的服务", "No matching services";
    SEARCH_AND_FILTER_CLEAR = "清除搜索和筛选", "Clear Search and Filter";
    SERVICES_WHAT = "这里列出 Windows 的服务。不包含驱动程序，也不包含每位用户的服务所用的模板。目前账号没有权限查询的服务，Windows 会直接略过而不告知，所以清单可能不完整。要改启动类型，可以使用 Windows 的“服务”工具；系统监控不会代为打开它。", "This lists Windows services. It leaves out drivers and the templates for per-user services. Windows skips services your account can’t query without saying so, so the list may be incomplete. To change a startup type, use the Services app in Windows. System Monitor won’t open it for you.";
    SERVICES_LACK = "服务清单{}", "Service list: {}";
    SERVICE_CONFIGS_LACK = "启动类型、说明、命令行和账号{}", "Startup types, descriptions, command lines, and accounts: {}";
    SERVICES_REFUSED = "有 {} 个服务的部分内容被 Windows 拒绝，管理员才看得到。", "Windows denied access to some details of {} [service|services]. Only an administrator can see them.";
    SERVICE_DISPLAY = "显示名称", "Display name";
    SERVICE_NAME = "服务名称", "Service name";
    SERVICE_STATE = "状态", "Status";
    SERVICE_START = "启动类型", "Startup type";
    SERVICE_TRIGGER = "触发条件", "Trigger";
    SERVICE_ABOUT = "说明", "Description";
    SERVICE_COMMAND = "服务命令行", "Service command line";
    SERVICE_ACCOUNT = "执行账号", "Log on as";
    SERVICE_KIND = "执行方式", "Runs in";
    NO_DISPLAY = "没有显示名称，这是服务名称", "no display name, this is the service name";
    SERVICE_RUNNING = "执行中", "Running";
    SERVICE_STOPPED = "已停止", "Stopped";
    SERVICE_STARTING = "正在启动", "Starting";
    SERVICE_STOPPING = "正在停止", "Stopping";
    SERVICE_RESUMING = "正在继续", "Resuming";
    SERVICE_PAUSING = "正在暂停", "Pausing";
    SERVICE_PAUSED = "已暂停", "Paused";
    START_AUTOMATIC = "自动", "Automatic";
    START_LATE = "自动（延迟启动）", "Automatic (Delayed Start)";
    START_MANUAL = "手动", "Manual";
    START_DISABLED = "停用", "Disabled";
    HAS_TRIGGER = "有触发条件", "Has a trigger";
    HAS_NO_TRIGGER = "没有", "None";
    TRIGGER_WHAT = "有触发条件的服务，可能不依启动类型执行。", "A service with a trigger may not follow its startup type.";
    KIND_OWN = "由独立进程执行", "A process of its own";
    KIND_SHARED = "由共用进程执行", "A shared process";
    KIND_EITHER = "登记为独立和共用进程都可以", "Its own or a shared process";
    SERVICE_GONE = "已移除", "Removed";
    SERVICE_LOST = "选取的服务已移除：{}", "The selected service was removed: {}";
    SERVICE_NOT_CHOSEN = "不能选取：这个服务已移除", "Can’t select it. This service was removed";
    SERVICE_NOTHING_CHOSEN = "还没有选取服务", "No service selected";
    SERVICES_ALL = "全部", "All";
    SERVICES_ONLY_RUNNING = "执行中", "Running";
    SERVICES_ONLY_STOPPED = "已停止", "Stopped";
    SERVICES_ONLY = "看哪些服务", "Services to show";
    SERVICES_HEADLINE = "{} 个服务正在执行", "{} [service is|services are] running";
    SERVICES_REMARK = "只能查看。在设置里打开管理员后，可以启动和停止。", "View only. To start and stop services, turn on Read as Administrator in Settings.";
    SERVICES_ASKS = "启动或停止服务时，Windows 会再问你一次。", "Windows asks you again when you start or stop a service.";
    SERVICE_STOP = "停止", "Stop";
    SERVICE_START_IT = "启动", "Start";
    SERVICE_STOPS = "正在停止 {}，请在 Windows 的窗口里确认", "Stopping {}. Confirm it in the Windows dialog";
    SERVICE_STARTS = "正在启动 {}，请在 Windows 的窗口里确认", "Starting {}. Confirm it in the Windows dialog";
    SERVICE_IS_STOPPED = "已停止 {}", "{} was stopped";
    SERVICE_IS_STARTED = "已启动 {}", "{} was started";
    SERVICE_UNSAID = "不能确认 {} 有没有照做：执行的程序没有回报结果。请看清单里的状态。", "Can’t confirm whether {} did what was asked. The helper that carries it out didn’t report a result. Check the status in the list.";
    SERVICE_ENDED = "{} 启动后自己停止了。有些服务没有事情可做时会这样", "{} started, then stopped by itself. Some services do this when they have nothing to do";
    SERVICE_AT_IT = "{} 还没有完成，请看清单里的状态", "{} hasn’t finished yet. Check the status in the list";
    SERVICE_NOT_STOPPED = "没有停止 {}：{}", "{} wasn’t stopped. {}";
    SERVICE_NOT_STARTED = "没有启动 {}：{}", "{} wasn’t started. {}";
    SERVICE_NEEDED_BY = "正在运行的 {} 需要它。要先停止那些服务", "Running services need it: {}. Stop those first";
    SERVICE_NEEDED_BY_MORE = "正在运行的 {} 等 {} 个服务需要它。要先停止那些服务", "Running services need it: {}, and others, {} in total. Stop those first";
    SERVICE_NEEDED_BY_SOME = "正在运行的其他服务需要它", "Other running services need it";
    SERVICE_STAYS = "它现在不接受停止", "It can’t be stopped right now";
    SERVICE_SILENT = "它没有及时回应 Windows", "It didn’t respond to Windows in time";
    SERVICE_DISABLED = "它的启动类型是“已禁用”，Windows 不会启动它", "Its startup type is “Disabled”, so Windows won’t start it";
    SERVICE_NO_LONGER = "已经没有这个服务", "This service no longer exists";
    SERVICE_NEEDS_OTHER = "它需要的另一个服务没有启动", "Another service it needs didn’t start";
    SERVICE_CHANGES = "它正在改变状态", "Its status is changing";
    SERVICE_OWN = "系统监控正在用它读取数据", "System Monitor is using it to read data";
    /// Of whatever is done once for an administrator.
    ACT_NEEDS_READER = "要先在设置里打开“用管理员身份读取”", "Turn on “Read as Administrator” in Settings first";
    ACT_ASKS = "正在处理 {}，请在 Windows 的窗口里确认", "Working on {}. Confirm it in the Windows dialog";
    ACT_CHANGED = "它已经和画面显示的不同，请看过更新后的内容再操作", "It’s no longer what was shown. Check the updated content and try again";
    ACT_NO_READER = "读取服务不在这台电脑上，请在设置里重新打开“用管理员身份读取”", "The reading service isn’t on this PC. Turn on “Read as Administrator” in Settings again";
    ACT_DENIED = "Windows 连管理员也不允许", "Windows doesn’t allow it even for an administrator";
    ACT_FAILED = "Windows 没有完成，错误编号 {}", "Windows didn’t complete it (error {})";
    NOT_COPIED_SERVICE = "没有复制：“{}”可能含有密码或个人信息，系统监控不提供复制它的方式", "Not copied. “{}” may contain passwords or personal information, so System Monitor has no way to copy it";
    GO_TO_PROCESS = "前往进程", "Go to Process";
    GO_TO_PROCESS_NOT = "不能前往进程：{}", "Can’t go to the process. {}";
    GOING_TO_PROCESS = "正在核对进程…", "Checking the process…";
    PROCESS_NOT_ITS = "没有前往进程：它已经不在原本显示的那个进程里，请看更新后的清单", "Didn’t go to the process. It’s no longer in the process that was shown. Check the updated list";
    PROCESS_NOT_SAME = "没有前往进程：它已经结束，或编号换给了别的进程", "Didn’t go to the process. It ended, or its PID went to another process";
    PROCESS_NOT_SURE = "没有前往进程：无法确认现在是不是同一个进程", "Didn’t go to the process. There’s no telling whether it’s still the same one";
    PROCESS_NOT_LISTED = "没有选取进程：进程页已暂停，暂停时的清单里没有它。继续更新后再试一次", "Process not selected. The Processes page is paused, and its list doesn’t include it. Resume updates and try again";
    PROCESS_NOT_THERE = "没有选取进程：清单里没有它", "Process not selected. It isn’t in the list";
    SERVICE_NOT_LISTED = "没有选取服务：服务页已暂停，暂停时的清单里没有它。继续更新后再试一次", "Service not selected. The Services page is paused, and its list doesn’t include it. Resume updates and try again";
    SERVICE_NOT_THERE = "没有选取服务：它已移除", "Service not selected. It was removed";
    SERVICES_OF = "{} 个服务", "{} [service|services]";
    SERVICES_OF_PROCESS = "这个进程正在执行的服务", "Services running in this process";
    SERVICES_OF_NONE = "Windows 没有回报这个进程在执行任何服务", "Windows didn’t report any services running in this process";
    SERVICES_OF_MORE = "{}，还有 {} 个。按 Enter 在详细资料里看全部", "{}, and {} more. Press Enter to see all of them in the details";
    SERVICES_OF_LIST = "服务：{}", "Services: {}";
    SERVICES_OF_LACK = "服务标示{}", "Service labels: {}";
    SERVICE_GO = "按 Enter 或“前往服务”，在服务页查看它", "Press Enter or choose “Go to Service” to see it on the Services page";
    GO_TO_SERVICE = "前往服务", "Go to Service";
    GO_TO_SERVICE_NOT = "没有选取服务：服务清单{}", "Service not selected. Service list: {}";
    GO_TO_SERVICE_GONE = "没有前往服务：选取的服务已经不在这个进程里，请先选取另一个", "Didn’t go to the service. It’s no longer in this process. Select another one first";
    NOT_COPIED_SERVICE_GONE = "没有复制：选取的服务已经不在这个进程里，请先选取另一个", "Not copied. The selected service is no longer in this process. Select another one first";
    SERVICE_NTH = "服务 {}", "Service {}";
    SERVICE_NAME_IS = "，服务名称 ", ", service name ";
    SERVICE_STATE_IS = "，{}", ", {}";
    NO_SERVICES = "没有", "None";

    LINKS = "连接", "Connections";
    LINKS_SEARCH = "搜索进程名称或 IP 地址，数字也比对进程编号和端口；最多 256 个字", "Search process names or IP addresses. Numbers also match PIDs and ports. Up to 256 characters";
    LINKS_COUNT = "共 {} 个连接项目", "{} [connection|connections]";
    LINKS_FOUND = "符合 {} 个，共 {} 个连接项目", "{} of {} [connection|connections]";
    LINKS_NONE = "目前没有连接项目", "No connections right now";
    LINKS_NONE_READ = "没有读到任何连接项目，原因在下面", "No connections could be read. The reason is below";
    LINKS_NONE_FOUND = "没有符合条件的连接项目", "No matching connections";
    LINKS_WHAT = "清单是每次更新当下的内容，存在时间比更新间隔短的连接可能不会出现。不包含虚拟机、容器等有自己网络的环境里面的连接。清单不代表连接是否安全。", "The list shows what’s there at each update, so connections shorter than the update interval may not appear. It leaves out connections inside virtual machines, containers, and anything else with a network of its own. The list doesn’t say whether a connection is safe.";
    LINKS_ALL = "全部", "All";
    LINKS_ONLY_TCP = "TCP", "TCP";
    LINKS_ONLY_UDP = "UDP", "UDP";
    LINKS_ONLY_LISTENING = "监听", "Listening";
    LINKS_ONLY_CONNECTED = "已连接", "Connected";
    LINKS_ONLY = "看哪些连接", "Connections to show";
    LINKS_HEADLINE = "{} 个程序在用网络", "{} [app is|apps are] using the network";
    LINKS_REMARK = "只显示谁连到哪里，不代表安全或不安全。", "Shows only who connects where, not whether it’s safe.";
    LINKS_JOINED = "{} 个连接", "{} [connection|connections]";
    LINKS_JOINED_SPEED = "{} 个连接　↓ {}　↑ {}", "{} [connection|connections]\u{2003}↓ {}\u{2003}↑ {}";
    LINK_PROTOCOL = "协议", "Protocol";
    LINK_LOCAL = "本机地址和端口", "Local address and port";
    LINK_REMOTE = "远程地址和端口", "Remote address and port";
    LINK_STATE = "状态", "State";
    LINK_RECEIVED = "下载", "Download";
    LINK_SENT = "上传", "Upload";
    LINK_SPEED = "下载和上传合计", "Download plus upload";
    LINKS_BY = "怎样归类", "Group by";
    LINKS_BY_PROGRAM = "按程序", "By App";
    LINKS_BY_ADDRESS = "按地址", "By Address";
    LINKS_SPEED = "↓ {}　↑ {}", "↓ {}\u{2003}↑ {}";
    LINKS_PROGRAMS = "{} 个程序，用得最多的在最前面。", "{} [app|apps], the busiest first.";
    LINKS_ADDRESSES = "{} 个地址，用得最多的在最前面。", "{} [address|addresses], the busiest first.";
    LINKS_ADDRESSES_HEADLINE = "连到 {} 个地址", "Connected to {} [address|addresses]";
    LINKS_SHORT = "有一部分没有来得及记下，实际的网速比这里高。", "Some traffic couldn’t be recorded in time, so actual speeds are higher than shown here.";
    LINK_WAITS = "在端口 {} 等待", "Listening on port {}";
    LINK_AT_PORT = "端口 {}", "Port {}";
    LINK_LOCAL_ADDRESS = "本机地址", "Local address";
    LINK_LOCAL_PORT = "本机端口", "Local port";
    LINK_REACH = "接受范围", "Accepts from";
    LINK_REMOTE_ADDRESS = "远程地址", "Remote address";
    LINK_REMOTE_PORT = "远程端口", "Remote port";
    LINK_CREATED = "开始时间", "Started";
    LINK_SERVICES = "这个进程的服务", "Services in this process";
    LINK_OWNER = "进程对应", "Process match";
    LINK_NAME = "{} {}", "{} {}";
    LINK_NAME_BOTH = "{} {} 到 {}", "{} {} to {}";
    LINK_TIMES = "{} 笔相同", "{} identical";
    LINK_GONE = "已不在清单中", "No longer in the list";
    LINK_LOST = "选取的连接项目已不在清单中：{}", "The selected connection is no longer in the list: {}";
    LINK_NOT_CHOSEN = "不能选取：这个连接项目已不在清单中", "Can’t select it. This connection is no longer in the list";
    LINK_NOTHING_CHOSEN = "还没有选取连接项目", "No connection selected";
    REACH_ALL = "所有接口", "All interfaces";
    REACH_OWN = "只限本机", "This PC only";
    REACH_ONE = "特定地址", "A specific address";
    REACH_WHAT = "这不代表防火墙允许从外面连进来。", "This doesn’t mean the firewall lets anyone connect from outside.";
    OWNER_BY_TIME = "依时间先后推定", "Inferred from start times";
    OWNER_WHAT = "系统时间曾经往回调整，而且编号已换给别的进程时，可能标到错误的进程。", "If the system clock was ever set back and the PID went to another process, the wrong process may be shown.";
    LINK_OF_SEVERAL = "这个进程执行两个以上的服务，无法得知是哪一个服务使用这个连接。", "This process runs more than one service, so there’s no telling which of them uses this connection.";
    TCP_CLOSED = "已关闭", "Closed";
    TCP_LISTEN = "监听", "Listening";
    TCP_SYN_SENT = "正在连接", "Connecting";
    TCP_SYN_RECEIVED = "收到连接请求", "Connection requested";
    TCP_ESTABLISHED = "已连接", "Connected";
    TCP_FIN_WAIT_1 = "正在关闭（等待对方确认）", "Closing (waiting for the other side to confirm)";
    TCP_FIN_WAIT_2 = "正在关闭（等待对方关闭）", "Closing (waiting for the other side to close)";
    TCP_CLOSE_WAIT = "对方已关闭，等待本机程序关闭", "Closed remotely, waiting for the local app";
    TCP_CLOSING = "双方同时关闭", "Both sides closing";
    TCP_LAST_ACK = "等待最后确认", "Waiting for final confirmation";
    TCP_TIME_WAIT = "等待超时", "Waiting to time out";
    TCP_DELETE = "正在删除", "Deleting";
    COPY_REMOTE = "复制远程地址", "Copy Remote Address";
    COPY_REMOTE_NOT = "不能复制远程地址：{}", "Can’t copy the remote address. {}";
    COPIED_REMOTE = "已复制远程地址", "Remote address copied";
    NOT_COPIED_LOCAL = "没有复制：本机地址不能单独复制", "Not copied. The local address can’t be copied by itself";
    NOT_COPIED_REMOTE = "没有复制：一般复制不包含 IP 地址。需要时，请使用详细资料里的“复制远程地址”", "Not copied. A normal copy leaves out IP addresses. If you need it, use “Copy Remote Address” in the details";
    NOT_COPIED_NO_REMOTE = "没有复制：这个连接项目没有远程地址", "Not copied. This connection has no remote address";

    CLAIMED = "文件自己宣称，未经验证", "The file’s own claim, not verified";
    /// What became of something that is looked at closer, and when that was found.
    GONE_SINCE = "{}（{} 发现）", "{} (noticed at {})";
    HAS_ENDED = "已结束（{} 发现）", "Ended (noticed at {})";
    IS_UNSURE = "无法确认是不是同一个进程，已停止更新（{} 发现）", "Can’t tell if it’s still the same process, so updates stopped (noticed at {})";
    GO_TO_PARENT = "前往父进程", "Go to Parent Process";
    GO_TO_PARENT_NOT = "不能前往父进程：{}", "Can’t go to the parent process: {}";
    PARENT_NOT_THERE = "更新已暂停，列表里没有这个父进程，所以没有选取任何进程", "Updates are paused and the parent process isn’t in the list, so nothing was selected";
    OPEN_PLACE = "打开文件位置", "Open File Location";
    OPEN_PLACE_NOT = "不能打开文件位置：{}", "Can’t open the file location: {}";
    OPEN_PLACE_ADMINISTRATOR = "系统监控正以管理员身份运行，无法用一般权限打开文件夹，所以没有打开", "The folder wasn’t opened. System Monitor is running as administrator and can’t open it with standard rights";
    OPEN_PLACE_GONE = "文件已经不在原来的位置，所以没有打开", "The folder wasn’t opened. The file is no longer there";
    OPEN_PLACE_FAILED = "没能打开文件位置", "Couldn’t open the file location";
    OPEN_PLACE_ODD = "这个路径不能交给文件资源管理器", "File Explorer can’t be given this path";

    // Ending processes.
    END_PROCESS = "结束进程", "End Process";
    END_GROUP = "结束分组", "End Group";
    END_TREE = "结束进程树", "End Process Tree";
    END_WHAT = "会立即强制结束。没有保存的数据会丢失，而且无法恢复。", "This forces an end right away. Unsaved data is lost and can’t be recovered.";
    END_ASK = "{}？", "{}?";
    END_ASK_MANY = "{}？共 {} 个进程", "{} ({} [process|processes])?";
    END_CONFIRM = "结束 {} 个进程", "End {} [Process|Processes]";
    END_LIST = "要结束的进程", "Processes to end";
    END_ALL_ENDED = "这些进程都已经结束，没有可以结束的了", "All of these processes have ended. There’s nothing left to end";
    END_LOOKING = "正在重新读取要结束的进程…", "Reading the processes to end again…";
    END_BUSY = "前一次操作还没有结果，请等它完成", "Wait for the previous action to finish";
    END_CLOSING = "窗口正在关闭", "The window is closing";
    END_ALONE = "这个进程没有下层进程", "This process has no child processes";
    END_NO_NUMBERS = "这个 Windows 版本无法可靠地确认父子关系；“结束进程”和“结束分组”照常可用", "This version of Windows can’t reliably tell which process started which. “End Process” and “End Group” still work";
    END_NO_NUMBER = "无法确认这个进程和其他进程的父子关系", "Can’t tell how this process relates to others";
    END_OF_GROUP = "选取的是分组，不是一个进程", "A group is selected, not a single process";
    END_NOT = "不能{}：{}", "{} isn’t available. {}";
    END_ASKED_OTHER = "没有结束任何进程：另一个确认框已经打开，请先处理它，再重新操作。", "Nothing was ended. Another question was already open. Answer it first, then try again.";
    END_CREATED = "，建立于 ", ", created ";
    END_PATH = "路径：", "Path: ";
    END_LEVEL = "，第 {} 层", ", level {}";
    END_TAG_ENDED = "，已结束", ", ended";
    END_TAG_OTHER = "，其他用户的进程", ", another user’s process";
    END_TAG_SYSTEM = "，Windows 服务账号的进程", ", process of a Windows service account";
    END_TAG_BEYOND = "，要管理员身份", ", needs administrator rights";
    END_BELOW_ONE = "它有 {} 个下层进程，不会一起结束。", "It has {} child [process that won’t end|processes that won’t end] with it.";
    END_BELOW = "另有 {} 个下层进程不在清单里，不会一起结束。", "{} more child [process isn’t|processes aren’t] in the list and won’t end.";
    END_HIDDEN = "其中 {} 个因为搜索或收合，没有显示在进程页。", "{} of these [isn’t|aren’t] shown on the Processes page because of your search or a collapsed row.";
    END_CERTAIN = "只包含能确认父子关系的进程。", "Only processes known to have been started by it are included.";
    END_STILL = "另有 {} 个先前已经要求结束、仍在等待停止，没有列入。", "{} more [was|were] already asked to end and [is|are] still stopping, so [it isn’t|they aren’t] included.";
    END_OTHER = "其中 {} 个由另一个用户账号运行，结束后会影响那位用户；清单里已经标出。", "{} of these [runs|run] under another user’s account, and ending [it|them] affects that person. [It’s|They’re] marked in the list.";
    END_SYSTEM = "其中 {} 个由 Windows 的服务账号运行，结束后可能使某个系统功能或服务停止；清单里已经标出。", "{} of these [runs|run] under a Windows service account, and ending [it|them] may stop a system feature or service. [It’s|They’re] marked in the list.";
    END_BEYOND = "其中 {} 个要用管理员身份结束。确认之后，Windows 会再问你一次。", "{} of these [needs|need] administrator rights to end. After you confirm, Windows asks you again.";

    // Why one is not ended.
    KEPT_CRITICAL = "它是系统关键进程，结束后整台电脑可能立即死机", "It’s a critical system process, and ending it could crash the whole PC right away";
    KEPT_KERNEL = "它是 Windows 核心的进程，不是一般程序，不能安全结束", "It’s part of the Windows kernel, not an ordinary app, and can’t be ended safely";
    KEPT_SESSION = "它是登录会话的系统进程，结束后可能立即登出，或使桌面停止工作", "It’s a system process of your sign-in session, and ending it could sign you out or stop the desktop";
    KEPT_OWN = "它是系统监控自己，结束后无法回报结果", "It’s System Monitor itself, which then couldn’t report the result";
    KEPT_HOST = "它是启动系统监控的 FinalTools，结束后系统监控会一起关闭", "It’s the FinalTools that started System Monitor, and ending it would close System Monitor too";
    KEPT_UNSURE = "无法确认它是否受保护（{}）", "Can’t tell if it’s protected ({})";
    KEPT_UNKNOWN = "无法确认它是哪一个进程", "Can’t tell which process it is";
    KEPT_UNKNOWN_WHY = "无法确认它是不是清单里的那一个（{}）", "Can’t tell if it’s the one in the list ({})";
    NOT_ENDED = "没有结束 {}：{}。", "{} wasn’t ended. {}.";
    NOT_ENDED_MANY = "没有结束任何进程：其中有 {} 个受保护或无法确认。可以改为逐一结束其他进程。", "Nothing was ended, because {} of these [is|are] protected or can’t be identified. You can end the others one at a time.";
    NOT_ENDED_GONE = "没有打开确认框：选取的进程或分组已经结束。", "There’s nothing to confirm. The selected process or group has already ended.";
    NOT_ENDED_UNREAD = "没有结束任何进程：无法重新读取进程（{}）。", "Nothing was ended. Processes couldn’t be read again ({}).";
    NOT_ENDED_STILL = "没有打开确认框：已经要求结束，仍在等待停止。", "There’s nothing to confirm. It was already asked to end and is still stopping.";
    NOT_ENDED_ALONE = "没有打开确认框：这个进程已经没有下层进程。", "There’s nothing to confirm. This process no longer has child processes.";
    /// Without an administrator's rights.
    MAY_BE_REFUSED = "在设置里打开“用管理员身份读取”后也许可以，但仍可能被拒绝；说明在“关于”页。", "It may work once you turn on “Read as Administrator” in Settings, but could still be denied. See About for details.";
    /// With them, when what the service reads has not come yet.
    MAY_BE_LATE = "管理员读取已经打开，可能还没有读到它，请稍后再试一次。", "Reading as administrator is on, but may not have got to this one yet. Try again in a moment.";
    REFUSED_ALWAYS = "已经是管理员身份，但 Windows 仍然拒绝。", "Windows denied it even to an administrator.";

    // What came of it.
    END_IS = "{}：{}。", "{}: {}.";
    END_IS_WHY = "{}：{}，{}。", "{}: {}. {}.";
    END_COUNT = "{} {} 个", "{} ({})";
    END_ENDED = "已结束", "Ended";
    END_BEFORE = "原本就已结束", "Had already ended";
    END_GONE = "已经不在了", "No longer there";
    END_REFUSED = "被 Windows 拒绝", "Denied by Windows";
    END_NOT_YET = "尚未完成", "Not finished";
    END_NOT_DONE = "没有执行", "Not carried out";
    END_UNSAID = "结果不明", "Result unknown";
    END_UNSAID_WHY = "以管理员身份结束的程序没有回报结果，请看清单里它是否还在", "The helper that ends processes as administrator didn’t report a result. Check whether the process is still in the list";
    END_NOT_YET_WHY = "可能在等待设备或其他工作，停止后会自动更新", "It may be waiting for a device or other work. This updates once it stops";
    END_OTHERS = "因为其他目标没有结束", "Another target didn’t end";
    END_CLOSED = "窗口正在关闭", "The window is closing";
    END_NOT_RUN = "以管理员身份结束的程序没有运行", "The helper that ends processes as administrator didn’t run";
    END_NOTHING = "没有可以结束的进程，原本的目标都已经结束。", "There was nothing to end. All the targets had already ended.";
    END_LASTS = "已经结束的无法恢复。", "What has ended can’t be brought back.";
    END_NEW = "确认框打开后又看到 {} 个新的相关进程，没有包含在内；要结束它们，请重新操作。", "{} new related [process|processes] appeared after the question opened and [wasn’t|weren’t] included. To end [it|them], start again.";
    END_EACH = "查看每一个", "Show Each One";
    END_RESULTS = "每一个进程的结果", "Result for each process";
    TO_ABOUT = "前往说明", "Learn More";
    EARLIER = "先前要求结束的 {} 仍未停止。", "{}, asked to end earlier, still hasn’t stopped.";
    EARLIER_MANY = "先前要求结束的进程里，还有 {} 个仍未停止。", "Of the processes asked to end earlier, {} still [hasn’t|haven’t] stopped.";
    EARLIER_DONE = "先前要求结束、尚未停止的进程，现在都已经结束。", "The processes that were still stopping have all ended.";

    COLUMNS_CHOOSE = "选择栏位和栏宽", "Columns and Widths";
    COLUMNS_CHOOSE_WHAT = "停在一栏上时，按左右方向键可以改变它的宽度；也可以用鼠标拖动列表里标题的右边缘。", "On a column, press the Left or Right Arrow key to change its width. You can also drag the right edge of its header in the list.";
    COLUMN_WIDTH = "{}，宽 {}", "{}, width {}";
    COLUMN_FIXED = "这一栏一直显示，只能改变宽度。", "This column is always shown. Only its width can change.";

    // What is started when the person signs in.
    STARTUP = "启动项", "Startup Apps";
    STARTUP_SEARCH = "搜索名称、执行文件路径、文件说明或公司；最多 256 个字", "Search names, executable paths, file descriptions, or companies. Up to 256 characters";
    STARTUP_STATE = "状态", "Status";
    STARTUP_SCOPE = "范围", "Scope";
    STARTUP_SOURCE = "来源", "Source";
    STARTUP_PATH = "执行文件路径", "Executable path";
    STARTUP_COMMAND = "启动命令", "Startup command";
    STARTUP_PLACE = "来源位置", "Source location";
    STARTUP_SINCE = "停用时间", "Turned off on";
    STATE_ON = "启用", "On";
    STATE_OFF = "停用", "Off";
    STATE_MANAGED = "由组织管理", "Managed by your organization";
    SCOPE_USER = "目前用户", "This user";
    SCOPE_MACHINE = "全机", "All users";
    SOURCE_RUN = "注册表", "Registry";
    SOURCE_RUN_32 = "注册表（32 位）", "Registry (32-bit)";
    SOURCE_FOLDER = "启动文件夹", "Startup folder";
    SOURCE_FOLDER_ALL = "共用启动文件夹", "Shared startup folder";
    SOURCE_PACKAGE = "应用包", "App package";
    /// Whose it is, and what it is.
    PLACE_IS = "{}，{}", "{}, {}";
    PLACE_PACKAGE = "由应用自己的包声明", "Declared by the app’s own package";
    COMMAND_OF_PACKAGE = "由应用自己的包声明，没有启动命令", "Declared by the app’s own package, without a startup command";
    COMMAND_NONE = "没有可以显示的启动命令", "No startup command to show";
    SINCE_NONE = "没有停用", "Not turned off";
    SINCE_OTHER = "不是由系统监控停用，没有记录", "Not turned off by System Monitor, so there’s no record";
    BY_US = "由系统监控停用", "Turned off by System Monitor";
    STARTUP_BAD = "不是有效的启动命令", "Not a valid startup command";
    STARTUP_DAMAGED = "快捷方式无法辨认", "Unreadable shortcut";
    STARTUP_MISSING = "找不到文件", "File not found";
    STARTUP_PASSED = "不会执行", "Won’t run";
    BAD_NOT_TEXT = "它的内容不是文字，不是有效的启动命令。", "Its content isn’t text, so it isn’t a valid startup command.";
    BAD_EMPTY = "它的内容是空的，不是有效的启动命令。", "It’s empty, so it isn’t a valid startup command.";
    BAD_NO_NAME = "它没有名称，不是有效的启动命令。", "It has no name, so it isn’t a valid startup command.";
    DAMAGED_WHAT = "无法辨认这个快捷方式的内容，所以不知道它会执行什么。", "This shortcut can’t be read, so there’s no telling what it runs.";
    MISSING_WHAT = "找不到它要执行的文件。仍然可以停用或启用。", "The file it runs can’t be found. You can still turn it on or off.";
    LONG_WHAT = "启动命令超过 260 个字，超过了 Windows 说明文件所写的上限，所以可能不会执行。", "The startup command is longer than 260 characters, the limit Windows documents, so it may not run.";
    PASSED_WHAT = "组织的原则让 Windows 略过这个来源，即使状态是启用也不会执行。", "Your organization’s policy makes Windows skip this source, so this won’t run even if it’s on.";
    STARTUP_WHAT = "这里列出登录 Windows 时自动执行的程序。不包含计划任务、系统服务、只执行一次的项目（RunOnce）、由组织原则指定的程序，以及其他账号的启动项，所以清单以外仍可能有程序在登录时执行。", "This lists apps that run when you sign in to Windows. It leaves out scheduled tasks, services, items that run only once (RunOnce), apps set by your organization’s policy, and the startup apps of other accounts, so more may run at sign-in than you see here.";
    STARTUP_COUNT = "共 {} 个启动项", "{} startup [app|apps]";
    STARTUP_FOUND = "符合 {} 个，共 {} 个启动项", "{} of {} startup [app|apps]";
    STARTUP_HEADLINE = "登录时会启动 {} 个程序", "{} [app starts|apps start] when you sign in";
    /// Not all places could be read, or of some it is not known whether they are started.
    STARTUP_HEADLINE_LEAST = "登录时至少会启动 {} 个程序", "At least {} [app starts|apps start] when you sign in";
    STARTUP_REMARK = "停用的下次登录就不会启动，程序本身还在。", "Apps you turn off won’t start at your next sign-in. The apps themselves stay.";
    STARTUP_REMARK_ALL = "停用的下次登录就不会启动，程序本身还在。改所有用户的启动项时，Windows 会再问你一次。", "Apps you turn off won’t start at your next sign-in. The apps themselves stay. Windows asks you again when you change a startup app for all users.";
    STARTUP_NONE = "这些来源里没有启动项", "No startup apps in these sources";
    STARTUP_NONE_READ = "没有读到任何启动项，原因在下面", "No startup apps could be read. The reason is below";
    STARTUP_NONE_FOUND = "没有符合搜索的启动项", "No matching startup apps";
    STARTUP_STILL_READING = "还在读取：{}", "Still reading: {}";
    STARTUP_LOST_GONE = "选取的启动项已不在清单里：{}", "The selected startup app is no longer in the list: {}";
    STARTUP_NOT_CHOSEN = "不能选取：这个启动项已不在清单里", "Can’t select it. This startup app is no longer in the list";
    STARTUP_NOTHING_CHOSEN = "还没有选取启动项", "No startup app selected";
    STARTUP_GONE = "已不在清单里", "No longer in the list";
    STARTUP_SETTINGS = "前往 Windows 启动设置", "Open Windows Startup Settings";
    STARTUP_SETTINGS_FAILED = "没能打开 Windows 设置。请从开始菜单打开“设置”，再选“应用”里的“启动”", "Couldn’t open Windows Settings. Open Settings from the Start menu, then choose Apps > Startup";
    STARTUP_SETTINGS_ADMINISTRATOR = "系统监控正以管理员身份运行，无法用一般权限打开 Windows 设置，所以没有打开。请从开始菜单打开“设置”，再选“应用”里的“启动”", "Windows Settings wasn’t opened. System Monitor is running as administrator and can’t open it with standard rights. Open Settings from the Start menu, then choose Apps > Startup";
    NOT_COPIED_STARTUP = "没有复制：启动命令可能含有密码，系统监控不提供复制它的方式", "Not copied. A startup command may contain passwords, so System Monitor has no way to copy it";

    SWITCH_OFF = "停用", "Turn Off";
    SWITCH_ON = "启用", "Turn On";
    SWITCH_NOT_OFF = "不能停用：{}", "Can’t turn it off. {}";
    SWITCH_NOT_ON = "不能启用：{}", "Can’t turn it on. {}";
    SWITCHING = "正在处理：{}", "Working on {}";
    SWITCH_BUSY = "前一次操作还没有结果，请等它完成", "Wait for the previous action to finish";
    LOCKED_MACHINE = "它影响这台电脑的所有账号。在设置里打开“用管理员身份读取”后可以改，也可以到 Windows 启动设置里改", "It affects every account on this PC. To change it, turn on “Read as Administrator” in Settings, or go to Windows Startup settings";
    LOCKED_PACKAGE = "应用包的启动项只能在 Windows 启动设置里改", "Startup apps from app packages can only be changed in Windows Startup settings";
    LOCKED_BAD = "它不是有效的启动命令，系统监控不修改它", "It isn’t a valid startup command, so System Monitor leaves it alone";
    LOCKED_NAME = "它的名称里有 U+0000，不能保证只改到这一个", "Its name contains U+0000, so there’s no guarantee that only this one would change";
    LOCKED_UNSURE = "Windows 为它保存的启用状态，系统监控不认得，所以不修改。请到 Windows 启动设置里查看", "System Monitor doesn’t recognize the on or off status Windows stores for it, so it leaves it alone. Check Windows Startup settings";
    LOCKED_UNAVAILABLE = "读不到它目前的启用状态", "Its current status can’t be read";
    LOCKED_NOT_READ = "无法核对它目前的内容（{}），所以不修改。请到 Windows 启动设置里改", "Its current content couldn’t be checked. {}. Change it in Windows Startup settings instead";
    LOCKED_RECORDS = "停用记录现在读不到或无法辨认，不能记下是由系统监控停用的", "The turn-off record can’t be read right now, so there’s no way to note that System Monitor turned it off";
    LOCKED_CUT = "停用之后它的内容可能变了，而启动命令太长，看不到全文。请到 Windows 启动设置里启用", "It may have changed since it was turned off, and its startup command is too long to show in full. Turn it on in Windows Startup settings";
    LOCKED_NO_COMMAND = "停用之后它的内容可能变了，而系统监控读不出它的启动命令。请到 Windows 启动设置里启用", "It may have changed since it was turned off, and System Monitor can’t read its startup command. Turn it on in Windows Startup settings";
    SWITCH_ASK = "启用“{}”？", "Turn On “{}”?";
    SWITCH_ASK_CHANGED = "停用之后，它的内容已经和当时不同。请先看目前的启动命令，再决定是否仍要启用。", "It has changed since it was turned off. Check its current startup command before you decide.";
    SWITCH_ASK_UNKNOWN = "停用记录读不到、无法辨认，或有不认得的部分，所以无法核对停用之后它的内容有没有改变。启用之后，Windows 为它保存的内容也可能和停用之前不同。请先看目前的启动命令，再决定是否仍要启用。", "The turn-off record can’t be read or has parts that aren’t recognized, so there’s no telling whether it has changed since it was turned off. Once it’s on, what Windows stores for it may also differ from before. Check its current startup command before you decide.";
    SWITCH_ASK_COMMAND = "目前的启动命令", "Current startup command";

    SWITCHED_OFF = "已停用 {}。之后登录时，Windows 不再执行它；目前正在执行的程序不受影响。", "{} is off. Windows won’t run it when you sign in. If it’s running now, it keeps running.";
    SWITCHED_ON = "已启用 {}。下次登录时才会执行，现在不会启动它。", "{} is on. It starts at your next sign-in, not now.";
    SWITCHED_ON_DOUBTFUL = "已启用 {}，启用状态已经改变。{}", "{} is on, and its status has changed. {}";
    SWITCH_UNCHANGED = "没有改变 {}：{}。", "{} wasn’t changed. {}.";
    SWITCH_WHY_LONG = "它的名称太长，不能交给管理员程序处理；可以在 Windows 的启动设置里切换", "Its name is too long to pass to the administrator helper. You can turn it on or off in Windows Startup settings";
    SWITCH_UNSURE = "无法确认 {} 目前的状态：{}。请看清单或 Windows 启动设置里的状态。", "Can’t confirm the current status of {}. {}. Check it in the list or in Windows Startup settings.";
    SWITCH_WHY_BUSY = "另一个修改正在进行，等了 5 秒仍未结束", "Another change is in progress and didn’t finish within 5 seconds";
    SWITCH_WHY_GONE = "它已经不存在", "It no longer exists";
    SWITCH_WHY_OTHER = "它的内容已经和画面显示的不同，请看过更新后的内容再操作", "It’s no longer what was shown. Check the updated content and try again";
    SWITCH_WHY_SWITCHED = "它的启用状态已经被其他程序改变", "Another app changed its status";
    SWITCH_WHY_NOT_READ = "无法核对它目前的内容，{}", "Its current content couldn’t be checked. {}";
    SWITCH_WHY_RECORDS = "停用记录读不到或无法辨认，所以没有停用", "The turn-off record can’t be read, so it wasn’t turned off";
    SWITCH_WHY_NOT_SAVED = "停用记录无法保存（{}），所以没有停用", "The turn-off record couldn’t be saved, so it wasn’t turned off. {}";
    SWITCH_WHY_ASK = "启用前需要先确认，请再操作一次", "You need to confirm before it’s turned on. Try again";
    SWITCH_WHY_DENIED = "Windows 拒绝修改", "Windows denied the change";
    SWITCH_WHY_REFUSED = "Windows 没有完成修改（错误 {}）", "Windows didn’t complete the change (error {})";
    SWITCH_WHY_NOT_ON_DISK = "Windows 没有确认启用状态已经写到磁盘，断电后可能是另一个状态", "Windows didn’t confirm that the status was written to disk, so it may be different after a power loss";
    SWITCH_WHY_NOT_TAKEN = "重新读取后，启用状态不是预期的样子", "Read again, its status wasn’t what it should be";

    RECORDS_BUSY = "暂时读不到停用记录，会自动再试。现在无法得知哪些是由系统监控停用的，也不能停用；仍然可以启用，但每次都会先询问。", "The turn-off record can’t be read right now. System Monitor keeps trying. Until then, it can’t show which apps it turned off, and you can’t turn any off. You can still turn them on, but you’re asked each time.";
    RECORDS_BROKEN = "无法辨认停用记录，原来的内容不会改变。现在无法得知哪些是由系统监控停用的，也不能停用；仍然可以启用，但每次都会先询问。", "The turn-off record can’t be read. The original stays as it is. For now, System Monitor can’t show which apps it turned off, and you can’t turn any off. You can still turn them on, but you’re asked each time.";
    RECORDS_UNKNOWN = "停用记录里有这个版本不认得的部分，会照原样保留；启用没有标示的停用项目时会先询问。", "The turn-off record has parts this version doesn’t recognize. They’re kept as they are. You’re asked before you turn on an app that isn’t marked.";
    RECORDS_BEGIN = "保留原件并重新开始记录", "Keep Original and Start a New Record";
    RECORDS_BEGUN = "已重新开始记录，可以停用了。原件保留在 {}", "A new record was started, so you can turn apps off again. The original is kept at {}";
    RECORDS_READABLE = "停用记录现在读得到，没有重新开始", "The turn-off record can be read again, so no new one was started";
    RECORDS_NOT_KEPT = "没有重新开始记录：无法另外保留原件。{}。原件没有改变。", "No new record was started. The original couldn’t be kept separately. {}. The original is unchanged.";
    RECORDS_NOT_SAVED = "没有重新开始记录：新的记录无法保存。{}。原件没有改变。", "No new record was started. It couldn’t be saved. {}. The original is unchanged.";
    RECORDS_KEPT = "停用记录的原件", "Saved originals of the turn-off record";
    RECORDS_KEPT_WHAT = "停用记录无法辨认而重新开始时，会先另外保留那一份原件，最多 3 份。", "If the turn-off record can’t be read and you start a new one, the original is kept separately. Up to 3 are kept.";
    RECORDS_KEPT_CLEAR = "清除停用记录的原件", "Clear Originals of the Turn-Off Record";
    RECORDS_KEPT_CLEAR_ASK = "清除停用记录的所有原件？", "Clear All Originals of the Turn-Off Record?";
    RECORDS_KEPT_CLEAR_WHAT = "会删除 {} 份停用记录的原件，无法复原。目前的停用记录和所有启动项都不变。", "This deletes {} [original|originals] of the turn-off record and can’t be undone. The current record and all startup apps stay as they are.";
    RECORDS_KEPT_CLEARED = "停用记录的原件已清除", "Originals of the turn-off record cleared";

    // The page of the computer as a whole.
    PERFORMANCE = "效能", "Performance";
    PROCESSOR = "处理器", "CPU";
    MEMORY = "内存", "Memory";
    DISK = "磁盘", "Disk";
    NETWORK = "网络", "Network";
    CARD = "显卡", "GPU";
    BATTERY = "电池", "Battery";
    NETWORK_TOTAL = "网络合计", "Network total";
    ITEMS = "项目", "Items";
    VIRTUAL_COUNT = "虚拟接口（{}）", "Virtual interfaces ({})";
    DEVICE_GONE = "已移除或已中断", "Removed or disconnected";
    DEVICE_GONE_SAID = "已移除或已中断：{}", "Removed or disconnected: {}";
    NO_HARDWARE = "没有已连接的硬件接口", "No connected hardware interface";
    LESS_THAN = "小于 {}", "Under {}";
    BOTH_RATES = "{}（{}）", "{} ({})";
    WITH_SHARE = "{}（{}）", "{} ({})";
    SPACE = "  ", "  ";
    USAGE = "使用率", "Utilization";
    USAGE_ALL = "整机使用率", "Total utilization";
    USAGE_WHAT = "所有逻辑处理器不在闲置的时间比例，不按频率加权，所以可能和其他工具的数字不同。", "The share of time logical processors aren’t idle, not weighted by clock speed, so it may differ from what other tools show.";
    PROCESSOR_NUMBER = "处理器 {}", "CPU {}";
    PROCESSOR_IN_GROUP = "群组 {} 处理器 {}", "Group {} CPU {}";
    MEMORY_USED = "使用中", "In use";
    MEMORY_FREE = "可用", "Available";
    MEMORY_TOTAL = "总量", "Total";
    MEMORY_CURVE = "使用中占总量、已提交占上限", "In use of the total, committed of the limit";
    COMMITTED = "已提交", "Committed";
    COMMIT_LIMIT = "提交上限", "Commit limit";
    COMMITTED_WHAT = "已提交是 Windows 已经答应提供给程序的内存，可能大于实体内存的总量。", "Committed is memory Windows has promised to apps. It can be more than the physical memory in the PC.";
    ACTIVE = "活动时间", "Active time";
    ACTIVE_WHAT = "活动时间是磁盘不在闲置的时间比例，接近 100% 不代表已经达到最高速度。", "Active time is the share of time the disk isn’t idle. Close to 100% doesn’t mean it’s at top speed.";
    DISK_READ = "读取", "Read";
    DISK_WRITTEN = "写入", "Write";
    DISK_CURVE = "读取和写入", "Read and write";
    DISK_KIND = "类型", "Type";
    DISK_SIZE = "容量", "Capacity";
    HARD_DISK = "硬盘", "HDD";
    SOLID_STATE = "固态硬盘", "SSD";
    VOLUME = "磁盘区 {}:", "Volume {}:";
    VOLUMES = "磁盘区", "Volumes";
    VOLUME_SPANS = "，同一个磁盘区也在：", ", same volume also on: ";
    VOLUME_LOST = "无法确认在哪个磁盘", "Can’t tell which disk it’s on";
    SPACE_ALL = "总容量 ", "Total ";
    SPACE_FREE = "剩余 ", "Free ";
    NO_LETTER = "没有盘符", "No drive letter";
    LETTER_UNSURE = "没有能确认在这个磁盘上的磁盘区", "No volume is known to be on this disk";
    RECEIVED = "接收", "Receive";
    SENT = "发送", "Send";
    RECEIVED_SHORT = "收 ", "Down ";
    SENT_SHORT = "发 ", "Up ";
    NETWORK_CURVE = "接收和发送", "Receive and send";
    NETWORK_KIND = "种类", "Type";
    HARDWARE = "硬件接口", "Hardware interface";
    VIRTUAL = "虚拟接口", "Virtual interface";
    TOTAL_WHAT = "只加总硬件接口。虚拟接口没有计入，因为同一份流量可能已经算在硬件接口里。", "Adds up hardware interfaces only. Virtual ones are left out, because the same traffic may already be counted there.";
    CARD_WHAT = "使用率是最忙的一个引擎，不是各引擎相加。", "Utilization is that of the busiest engine, not the sum of all engines.";
    DEDICATED = "专用显存", "Dedicated GPU memory";
    SHARED = "共享显存", "Shared GPU memory";
    BATTERY_LEFT = "剩余", "Remaining";
    BATTERY_STATE = "状态", "Status";
    CHARGING = "正在充电", "Charging";
    ON_BATTERY = "使用电池", "On battery";
    PLUGGED_IN = "已接电源", "Plugged in";
    OWN_MODEL = "型号", "Model";
    CLOCK = "频率", "Speed";
    PROCESS_COUNT = "进程", "Processes";
    THREAD_COUNT = "线程", "Threads";
    UP = "已开机", "Up time";
    UP_HOURS = "{} 小时", "{} hours";
    UP_DAYS = "{} 天 {} 小时", "{} [day|days], {} [hour|hours]";
    CORES = "核心", "Cores";
    COUNT = "{} 个", "{}";
    CORES_TWO_KINDS = "{} 个，其中 {} 个是能效核", "{} ({} efficiency)";
    LOGICAL = "逻辑处理器", "Logical processors";
    BASE_CLOCK = "基准频率", "Base speed";
    TEMPERATURE = "温度", "Temperature";
    WARNS_AT = "过热警告", "Overheat warning";
    DISK_NUMBER = "磁盘 {}", "Disk {}";
    TOTAL_OF = "{} 个硬件接口", "{} hardware [interface|interfaces]";
    CARD_CLOCK = "核心频率", "Core clock";
    POWER = "功耗", "Power";
    POWER_OF = " 上限", " of limit";
    POWER_WHAT = "功耗是占这张显卡功耗上限的比例，不是瓦数。", "Power is the share of this GPU’s power limit, not watts.";
    HOTTEST = "最高温度", "Highest temperature";
    FASTEST = "最高核心频率", "Highest core clock";
    DOT = " · ", " · ";
    SHARED_SHORT = "共享 {}", "Shared {}";
    ENGINE_BUSIEST = "最忙的", "Busiest";
    ENGINES = "引擎", "Engines";
    ENGINES_ALL = "一起看", "All at once";
    RANGE_1_SHORT = "1 分钟", "1 min";
    RANGE_10_SHORT = "10 分钟", "10 min";
    SPECIFICATIONS = "规格", "Specifications";
    MOST = "谁用得最多", "Using the most";
    MOST_OF_DISKS = "所有磁盘合计", "All disks together";
    MOST_OF_NETWORKS = "大约，所有网卡合计", "Estimate, all network adapters together";
    MOST_OF_CARD = "只算这张显卡", "This GPU only";
    MOST_NONE = "现在没有程序在用", "No app is using it right now";
    MOST_WHAT = "在进程页里按这一项排序", "Sort by this on the Processes page";
    RESUMED = "已继续更新", "Updates resumed";
    PERFORMANCE_PAUSED = "已暂停在 {}，读数仍在记录", "Paused at {}. Readings are still recorded";
    COPY_ITEM = "复制这个项目", "Copy This Item";
    /// Of the curves.
    CURVE_LIVES = "即时，关闭后不保留；只记住最近 10 分钟", "Live, and gone when you close the window. Only the last 10 minutes are remembered";
    RANGE_IS = "曲线范围：最近 {}", "Graph range: last {}";
    AGO = "{}前", "{} ago";
    AGO_BETWEEN = "{}前到{}前", "{} to {} ago";
    AGO_SINCE = "{}前到现在", "{} ago to now";
    NOW = "现在", "Now";
    TOP_IS = "上限 {}", "Top of graph {}";
    HOW_TO_READ = "把指针停在曲线上，或停在曲线后按左右方向键，可以看每一次的读数。", "To see each reading, point to the graph, or select it and press the Left or Right Arrow key.";
    HOW_TO_CHOOSE = "用上下方向键换一个逻辑处理器。", "Press the Up or Down Arrow key to move to another logical processor.";
    GAP_IS = "斜线和底下的横条：没有数值", "Hatching and the bar below it: no values";
    LOW_HIGH = "最低 {}，最高 {}", "Lowest {}, highest {}";
    NO_GAPS = "没有缺口", "no gaps";
    GAPS_ARE = "缺口共 {}", "gaps of {} in total";
    NO_VALUES = "没有数值", "No values";
    NO_VALUE_WHY = "没有数值（{}）", "No value: {}";
    RECORDED = "已记录 {}", "{} recorded";
    IS_PARTIAL = "其中有时没有计入全部接口", "not all interfaces were counted at times";
    NOT_READ_YET = "还没有读取", "Not read yet";
    NOT_RECORDED = "还没有开始记录", "Not recorded yet";
    GAP_SLEPT = "电脑睡眠或休眠", "the PC was asleep or hibernating";
    GAP_APART = "两次读取相隔太久，这一段没有采用", "two readings were too far apart, so this part isn’t used";
    SECONDS = "{} 秒", "{} sec";
    MINUTES = "{} 分钟", "{} min";
    MINUTES_SECONDS = "{} 分 {} 秒", "{} min {} sec";

    // Pages.
    SETTINGS = "设置", "Settings";
    PRIVACY = "隐私", "Privacy";
    ABOUT = "关于", "About";
    PAGE_FAILED = "“{}”页无法显示", "The “{}” Page Can’t Be Shown";
    PAGE_FAILED_WHY = "这一页发生错误，其他页面和设置不受影响。可以重试；仍然失败时，请到“关于”页复制诊断信息。", "Something went wrong on this page. Other pages and your settings aren’t affected. Try again. If that doesn’t help, copy the diagnostic info on the About page.";

    // Settings.
    GENERAL = "一般", "General";
    APPEARANCE = "外观", "Appearance";
    APPEARANCE_WHAT = "Windows 开启对比主题时，优先使用对比主题。", "If a contrast theme is on in Windows, it’s used instead.";
    APPEARANCE_SYSTEM = "跟随系统", "System";
    APPEARANCE_LIGHT = "浅色", "Light";
    APPEARANCE_DARK = "深色", "Dark";
    INTERVAL = "更新频率", "Update speed";
    INTERVAL_WHAT = "页面上的数值多久更新一次。", "How often the values on the pages update.";
    INTERVAL_1 = "每 1 秒", "Every second";
    INTERVAL_2 = "每 2 秒", "Every 2 seconds";
    INTERVAL_5 = "每 5 秒", "Every 5 seconds";
    VIEW = "查看方式", "View";
    VIEW_WHAT = "进程页怎样排列进程。", "How the Processes page arranges processes.";
    VIEW_GROUPS = "分组", "Groups";
    VIEW_LIST = "列表", "List";
    VIEW_TREE = "树状", "Tree";
    SORT = "排序的栏位", "Sort by";
    SORT_WHAT = "进程页依哪一栏排序。", "The column the Processes page is sorted by.";
    ORDER = "排序的方向", "Sort order";
    ORDER_WHAT = "没有值的一律排在最后。", "Anything without a value comes last.";
    FALLING = "由大到小", "Descending";
    RISING = "由小到大", "Ascending";
    SERVICES_SORT = "服务页排序的栏位", "Sort services by";
    SERVICES_SORT_WHAT = "服务页依哪一栏排序。", "The column the Services page is sorted by.";
    SERVICES_ORDER = "服务页排序的方向", "Sort order of services";
    LINKS_SORT = "连接页排序的栏位", "Sort connections by";
    LINKS_SORT_WHAT = "连接页依哪一栏排序。", "The column the Connections page is sorted by.";
    LINKS_ORDER = "连接页排序的方向", "Sort order of connections";
    PROCESSES_PAGE = "进程页", "Processes page";
    COLUMNS = "进程页的栏位", "Columns on the Processes page";
    COLUMNS_WHAT = "名称一定会显示。命令行只在详细资料里显示。", "The name is always shown. The command line appears only in the details.";
    PERFORMANCE_PAGE = "效能页", "Performance page";
    RANGE = "曲线范围", "Graph range";
    RANGE_WHAT = "效能页的曲线显示多长的时间。", "How much time the graphs on the Performance page cover.";
    RANGE_1 = "最近 1 分钟", "Last minute";
    RANGE_10 = "最近 10 分钟", "Last 10 minutes";
    EACH = "处理器的显示方式", "CPU graph";
    EACH_WHAT = "效能页怎样画处理器的曲线。", "How the Performance page draws the CPU.";
    EACH_ALL = "整体", "Overall";
    EACH_ONE = "各逻辑处理器", "Logical processors";
    COLUMN_WHAT = "进程页是否显示这一栏。", "Whether the Processes page shows this column.";
    COLUMN_SHOWN = "显示", "Shown";
    COLUMN_HIDDEN = "不显示", "Hidden";
    DEFAULT_IS = "默认：{}", "Default: {}";
    UNSAVED = "尚未保存", "Not saved yet";
    LOCKED = "设置已锁定，现在不能修改。", "Settings are locked and can’t be changed right now.";
    IS_NOW = "{}，目前是{}", "{}, currently {}";
    /// Between two sentences.
    NEXT = "\n", "\n";
    NEWS_GIVEN_UP = "消息太多，有 {} 条没有读出。", "There were too many messages, so {} [wasn’t|weren’t] read aloud.";
    LIST = "、", ", ";

    // The background, the start with Windows, and the keys (09).
    MENU_OPEN = "打开", "Open";
    MENU_BACKGROUND = "后台运行设置", "Background Settings";
    MENU_END = "完全结束", "Quit Completely";
    TRAY_OPEN = "系统监控：主窗口已开启", "System Monitor: window open";
    TRAY_BACKGROUND = "系统监控：后台运行中", "System Monitor: running in the background";
    LOOKS = "外观与更新", "Appearance and updates";
    SERVICES_AND_LINKS = "服务与连接", "Services and connections";
    OTHERS = "其他", "Other";
    THREE = "后台运行、开机启动与快捷键", "Background, startup, and shortcut";
    ON = "开启", "On";
    OFF = "关闭", "Off";
    NOW_IS = "目前：{}", "Currently: {}";
    BACKGROUND = "后台运行", "Run in the background";
    BACKGROUND_WHAT = "开启后，关闭主窗口时系统监控不结束，只在任务栏的通知区域留下图标；Windows 可能把它收在“显示隐藏的图标”里。FinalTools 启动时，系统监控也会直接在后台启动，不打开窗口。在后台时不读取进程、效能、服务和连接的数据。要完全结束，请在图标上按右键，选“完全结束”；这里的开关不会因此改变，下次 FinalTools 启动时还是会启动。", "When this is on, closing the window doesn’t quit System Monitor. Only its icon stays in the notification area of the taskbar, where Windows may tuck it under “Show hidden icons”. When FinalTools starts, System Monitor also starts in the background without opening a window. In the background, it doesn’t read data about processes, performance, services, or connections. To quit completely, right-click the icon and choose “Quit Completely”. That doesn’t change this switch, so it starts again the next time FinalTools does.";
    BACKGROUND_NONE = "不可用：这个版本的 FinalTools 还不能让插件留在后台，请先更新 FinalTools", "Not available. This version of FinalTools can’t keep extensions in the background. Update FinalTools first";
    BACKGROUND_ASKED = "正在等 FinalTools 回应", "Waiting for FinalTools";
    BACKGROUND_COMING = "已开启，正在等 Windows 建立图标", "On. Waiting for Windows to add the icon";
    BACKGROUND_FAILED = "已开启，但现在无法使用：Windows 一直没能在通知区域建立图标。关闭主窗口后，系统监控就会结束；下次启动时会再试", "On, but not working right now. Windows couldn’t add the icon to the notification area, so closing the window quits System Monitor. It tries again at the next start";
    BACKGROUND_ADMINISTRATOR = "已开启，但以管理员身份运行时没有作用：没有图标，关闭主窗口后就完全结束。从开始菜单以一般权限重新启动 FinalTools，再打开系统监控，就会恢复", "On, but with no effect when run as administrator. There’s no icon, and closing the window quits completely. To fix this, restart FinalTools from the Start menu with standard rights, then open System Monitor";
    BACKGROUND_NOT_DONE = "FinalTools 没有照做，后台运行维持原样，请再试一次", "FinalTools didn’t make the change, so this setting is as it was. Try again";
    BACKGROUND_NOTICE = "现在无法使用后台运行：Windows 一直没能在通知区域建立图标。关闭主窗口后，系统监控就会结束。设置没有改变，下次启动时会再试。", "System Monitor can’t run in the background right now. Windows couldn’t add the icon to the notification area, so closing the window quits it. Your setting is unchanged, and it tries again at the next start.";
    AUTOSTART = "开机启动", "Start with Windows";
    AUTOSTART_NONE = "不可用", "Not available";
    AUTOSTART_WHAT = "插件版没有自己的开机启动项：插件的程序文件放在一般权限可以修改的位置，登记成登录时执行并不安全，要由安装的版本提供。如果 FinalTools 设为随登录启动，而且上面的后台运行已开启，系统监控会随着它在后台运行。那时如果读不到设置，或 FinalTools 以管理员身份运行，系统监控就不会启动，也不会打开窗口。", "The extension has no startup entry of its own. Its files are in a place that standard rights can change, so running them at sign-in wouldn’t be safe. That takes an installed version. If FinalTools starts when you sign in and the background setting above is on, System Monitor starts with it in the background. If the settings can’t be read then, or FinalTools runs as administrator, System Monitor doesn’t start and opens no window.";
    SHORTCUT = "快捷键", "Shortcut";
    SHORTCUT_WHAT = "不论正在使用哪个程序，按下这组按键就叫出系统监控的主窗口，不做其他事。系统监控运行期间，其他程序收不到这组按键；系统监控没有运行时，它没有作用。系统监控只向 Windows 登记这一组按键，不监看键盘。", "Brings up the System Monitor window from any app, and does nothing else. While System Monitor runs, other apps don’t receive this shortcut. When it isn’t running, the shortcut does nothing. System Monitor registers only this shortcut with Windows and doesn’t watch the keyboard.";
    SHORTCUT_UNUSABLE = "{}，目前无法使用：{}", "{} can’t be used right now. {}";
    SHORTCUT_CHANGE = "改选", "Change";
    SHORTCUT_ANOTHER = "选择一组按键", "Choose a Shortcut";
    SHORTCUT_HOW = "要有 Ctrl、Alt、Shift 其中至少两个，再加上一个英文字母、数字或 F1～F11。可以在栏位里直接按下，也可以从清单选择。已被其他程序登记的组合可能不会送到栏位，这时请改用清单。", "Use at least two of Ctrl, Alt, and Shift, plus a letter, a number, or F1–F11. Press the keys in the field, or choose them from the list. A shortcut another app has registered may not reach the field. If so, use the list.";
    SHORTCUT_FIELD = "按下想用的组合", "Press a shortcut";
    SHORTCUT_FIELD_WHAT = "只有停在这个栏位时才接收按键。按 Tab、Shift+Tab 或 Esc 离开。", "Keys are read only while this field is selected. Press Tab, Shift+Tab, or Esc to leave it.";
    SHORTCUT_LIST = "从清单选择", "Choose from the List";
    SHORTCUT_WITH = "先选 Ctrl、Alt、Shift", "First choose at least two of Ctrl, Alt, and Shift";
    SHORTCUT_KEY = "再选另一个按键，选了就登记", "Then choose the other key to register the shortcut";
    SHORTCUT_DONE = "快捷键已改为 {}", "Shortcut changed to {}";
    SHORTCUT_USABLE = "{} 现在可以使用了", "{} works now";
    SHORTCUT_OFF = "快捷键已关闭", "Shortcut turned off";
    KEYS_NOT_THESE = "没有采用刚才的组合：{}。原来的设置不变。", "That shortcut wasn’t used. {}. Your earlier setting is unchanged.";
    KEYS_NOT = "没有采用 {}：{}。原来的设置不变。", "{} wasn’t used. {}. Your earlier setting is unchanged.";
    KEYS_WRITE = "在目前安装的键盘布局里，它会输入“{}”，用了就打不出来，请改选", "On one of your keyboard layouts it types “{}”, which you couldn’t type any more. Choose another";
    KEYS_TOO_FEW = "要有 Ctrl、Alt、Shift 其中至少两个", "It needs at least two of Ctrl, Alt, and Shift";
    KEYS_OTHER = "另一个按键要是英文字母、数字或 F1～F11", "The other key has to be a letter, a number, or F1–F11";
    KEYS_F12 = "F12 由 Windows 保留", "F12 is reserved by Windows";
    KEYS_WINDOWS = "含有 Windows 标志键的组合由 Windows 保留", "Shortcuts with the Windows key are reserved by Windows";
    KEYS_TAKEN = "这组按键已被 Windows 或其他程序使用，无法得知是哪一个，请改选", "Windows or another app already uses it, and there’s no telling which. Choose another";
    KEYS_REFUSED = "Windows 没有登记这组按键，原因不明", "Windows didn’t register it, for an unknown reason";

    RESET = "重置所有设置", "Reset All Settings";
    RESET_WHAT = "让所有设置回到默认值，后台运行和快捷键也会关闭；开机启动目前不可用，不会改变。历史记录会关闭，已有的记录都留着。启动项的状态、停用记录、诊断记录、保留的原件和窗口大小不受影响。", "Returns every setting to its default. Running in the background and the shortcut are turned off too. Starting with Windows isn’t available now, so it doesn’t change. History is turned off, and what’s recorded stays. Startup apps, the turn-off record, the diagnostic log, saved originals, and the window size aren’t affected.";
    RESET_ASK = "重置所有设置？", "Reset All Settings?";
    RESET_ASK_WHAT = "所有设置都会回到默认值，而且无法复原。后台运行和快捷键也会关闭，快捷键的组合不保留；开机启动目前不可用，不会改变。历史记录会关闭，保留范围回到默认值，已有的记录都留着。启动项的状态、停用记录、诊断记录、保留的原件和窗口状态不变。", "Every setting returns to its default, and this can’t be undone. Running in the background and the shortcut are turned off too, and the shortcut’s keys aren’t kept. Starting with Windows isn’t available now, so it doesn’t change. History is turned off, how much to keep returns to its default, and what’s recorded stays. Startup apps, the turn-off record, the diagnostic log, saved originals, and the window state don’t change.";
    RESET_DONE = "所有设置都已回到默认值", "All settings are back to their defaults";
    RESET_BUT_BACKGROUND = "其他设置都已回到默认值，但 FinalTools 没有照做，后台运行还开着；请再关闭一次", "The other settings are back to their defaults, but FinalTools didn’t make the change, so System Monitor still runs in the background. Turn it off again";
    RESET_FAILED = "没有重置，所有设置都维持原样：{}", "Nothing was reset. All settings are as they were. {}";

    LOG = "诊断记录", "Diagnostic log";
    LOG_WHAT = "用来排查系统监控自己的问题，不含命令行、账号、电脑名称或 IP 地址。合计不超过 10 MB，超过时先删最旧的。", "Helps find problems in System Monitor itself. It has no command lines, accounts, PC names, or IP addresses. It takes up to 10 MB, and the oldest entries are deleted first.";
    LOG_IS = "目前 {} 个文件，共 {}", "{} [file|files], {} in total";
    LOG_CLEAR = "清除诊断记录", "Clear Diagnostic Log";
    LOG_CLEAR_ASK = "清除所有诊断记录？", "Clear the Diagnostic Log?";
    LOG_CLEAR_WHAT = "会删除目前的 {} 个文件，共 {}，无法复原。之后会重新开始记录。", "This deletes the current {} [file|files], {} in total, and can’t be undone. Logging then starts over.";
    LOG_CLEARED = "诊断记录已清除", "Diagnostic log cleared";
    LOG_CLEAR_ALL = "会删除所有诊断记录，无法复原；目前无法取得文件的数量和大小。之后会重新开始记录。", "This deletes the whole diagnostic log and can’t be undone. The number and size of its files can’t be read right now. Logging then starts over.";
    LOG_NOT_CLEARED = "没有清除诊断记录：{}", "The diagnostic log wasn’t cleared. {}";
    LOG_LEFT = "还有 {} 个诊断记录文件没能删除：{}", "{} diagnostic log [file|files] couldn’t be deleted. {}";
    OPEN_FOLDER = "打开所在文件夹", "Open Folder";
    OPEN_FOLDER_FAILED = "没能打开文件夹。位置是 {}", "Couldn’t open the folder. It’s at {}";
    OPEN_FOLDER_ADMINISTRATOR = "系统监控正以管理员身份运行，无法用一般权限打开文件夹，所以没有打开。位置是 {}", "The folder wasn’t opened. System Monitor is running as administrator and can’t open it with standard rights. It’s at {}";

    KEPT = "保留的原件", "Saved originals";
    KEPT_WHAT = "设置无法辨认时，会先另外保留那一份原件，最多 3 份。", "If the settings can’t be read, the original file is kept separately first. Up to 3 are kept.";
    KEPT_NONE = "目前没有保留的原件", "No saved originals";
    KEPT_IS = "{}（{}）", "{} ({})";
    KEPT_CLEAR = "清除保留的原件", "Clear Saved Originals";
    KEPT_CLEAR_ASK = "清除所有保留的原件？", "Clear All Saved Originals?";
    KEPT_CLEAR_WHAT = "会删除 {} 份保留的原件，无法复原。目前的设置不变。", "This deletes {} saved [original|originals] and can’t be undone. Your current settings don’t change.";
    KEPT_CLEARED = "保留的原件已清除", "Saved originals cleared";
    KEPT_CLEAR_ALL = "会删除所有保留的原件，无法复原；目前无法取得数量。目前的设置不变。", "This deletes all saved originals and can’t be undone. How many there are can’t be read right now. Your current settings don’t change.";
    KEPT_NOT_CLEARED = "没有清除保留的原件：{}", "The saved originals weren’t cleared. {}";
    KEPT_LEFT = "还有 {} 份原件没能删除：{}", "{} [original|originals] couldn’t be deleted. {}";

    // Told at the top.
    ENDED_BADLY = "系统监控上次没有正常结束。设置和其他数据没有因此改变。", "System Monitor didn’t close properly last time. Your settings and other data weren’t changed by it.";
    ENDED_BADLY_HOST = "系统监控上次没有正常结束，可能是 FinalTools 或电脑中断造成的。设置和其他数据没有因此改变。", "System Monitor didn’t close properly last time, perhaps because FinalTools or the PC stopped. Your settings and other data weren’t changed by it.";
    SETTINGS_BUSY = "暂时读不到设置，现在使用默认值，也不能修改设置。会自动再试；已保存的设置没有改变。", "The settings can’t be read right now, so defaults are used and settings can’t be changed. System Monitor keeps trying. Your saved settings are unchanged.";
    SETTINGS_BACK = "已经读到设置并套用，可以修改了。", "The settings were read and applied. You can change them again.";
    SETTINGS_BROKEN = "无法辨认已保存的设置，现在使用默认值。做出选择之前不能修改设置，原来的内容不会改变；也可以先不选，其他功能照常。", "The saved settings can’t be read, so defaults are used. Until you choose what to do, settings can’t be changed, and the original file stays as it is. You can also leave this for later. Everything else works as usual.";
    SETTINGS_NEWER = "已保存的设置可能来自较新的版本，无法辨认，现在使用默认值。做出选择之前不能修改设置，原来的内容不会改变；也可以先不选，其他功能照常。", "The saved settings may come from a newer version and can’t be read, so defaults are used. Until you choose what to do, settings can’t be changed, and the original file stays as it is. You can also leave this for later. Everything else works as usual.";
    SETTINGS_GONE = "找不到已保存的设置，现在使用默认值。上一份的数据还在，做出选择之前不能修改设置；也可以先不选，其他功能照常。", "The saved settings can’t be found, so defaults are used. The previous copy is still there. Until you choose what to do, settings can’t be changed. You can also leave this for later. Everything else works as usual.";
    SETTINGS_LOST = "找不到先前的设置，现在使用默认值。历史记录没有改变。", "Your earlier settings can’t be found, so defaults are used. Your history is unchanged.";
    USE_PREVIOUS = "使用上一份可用的设置（保存于 {}）", "Use Last Working Settings (Saved {})";
    USE_PREVIOUS_UNDATED = "使用上一份可用的设置", "Use Last Working Settings";
    USE_DEFAULTS = "改用默认值", "Use Defaults";
    PREVIOUS_BUSY = "暂时读不到上一份可用的设置，会自动再试。", "The last working settings can’t be read right now. System Monitor keeps trying.";
    WILL_DROP = "选择之后，会删掉最旧的保留原件：{}", "After you choose, the oldest saved original is deleted: {}";
    CHOICE_DONE = "设置已套用，可以修改了。", "Settings applied. You can change them again.";
    CHOICE_DONE_KEPT = "设置已套用，可以修改了。原件保留在 {}", "Settings applied. You can change them again. The original is kept at {}";
    CHOICE_NOT_KEPT = "没有套用：无法另外保留原件。{}。原件没有改变，可以再选一次。", "Not applied. The original couldn’t be kept separately. {}. The original is unchanged, and you can choose again.";
    CHOICE_NOT_SAVED = "没有套用：选择的结果无法保存。{}。原件没有改变，可以再选一次。", "Not applied. Your choice couldn’t be saved. {}. The original is unchanged, and you can choose again.";
    /// Before the name of a file that was kept, or of the log.
    SAID_WITH_MARK = "{}，{}", "{}, {}";
    INVALID = "这些设置的内容不正确，先使用默认值：{}。修改之前，原来的内容会保留。", "These settings aren’t valid, so their defaults are used: {}. The original content is kept until you change them.";
    NOT_SAVED = "设置没有保存：{}。没有保存的是：{}。新的值现在照常使用，关闭后就会失去。", "Settings weren’t saved. {}. Not saved: {}. The new values work for now, but are lost when you close the window.";
    SAVED = "设置已保存", "Settings saved";
    PREVIOUS_BROKEN = "上一份设置的备份无法辨认，已经不会再更新它。目前的设置不受影响。", "The backup of your settings can’t be read and is no longer updated. Your current settings aren’t affected.";

    LEAVE_ASK = "还有设置没有保存", "Some Settings Aren’t Saved";
    LEAVE_WHAT = "已经再试过一次，仍然无法保存：{}。没有保存的是：{}。放弃后，它们会回到先前保存的值。", "System Monitor tried again and still couldn’t save them. {}. Not saved: {}. If you discard them, they return to the values saved before.";
    LEAVE = "放弃修改并关闭", "Discard and Close";

    // Why something could not be written or read.
    WHY_FULL = "磁盘已满，请先释放空间", "The disk is full. Free up some space";
    WHY_DENIED = "Windows 拒绝访问，请检查文件夹的权限", "Windows denied access. Check the folder’s permissions";
    WHY_IN_USE = "文件正被其他程序使用，请稍后再试", "Another app is using the file. Try again later";
    WHY_TOO_BIG = "内容超过 1 MB", "The content is larger than 1 MB";
    WHY_GONE = "找不到存放数据的位置", "The data location can’t be found";
    WHY_LATE = "磁盘一直没有回应", "The disk isn’t responding";
    WHY_OTHER = "Windows 错误 {}", "Windows error {}";

    // About.
    VERSION = "版本", "Version";
    VERSION_IS = "{}（Windows 组建 {}）", "{} (Windows build {})";
    UPDATE = "取得新版", "Updates";
    UPDATE_WHAT = "在 FinalTools 的插件商店更新。系统监控自己不会检查新版，也不会连接网络。", "Update it in the FinalTools extension store. System Monitor doesn’t check for new versions or connect to the network itself.";
    RIGHTS = "权限", "Rights";
    RIGHTS_NORMAL = "以一般权限运行。", "Running with standard rights.";
    RIGHTS_WHAT = "系统监控的窗口没有管理员权限。需要管理员身份的事，由装在 Program Files 里的小程序去做：读取由服务做，只读取；安装与移除它和处理器温度的驱动、启动与停止服务、改所有用户的启动项、结束别的账号或 Windows 服务账号的进程，每一次 Windows 都会先问你，做完那一件就结束。在设置里关掉“用管理员身份读取”后，后面三件也不会做。不提供“以管理员重新打开”：插件的程序文件放在一般权限可以修改的位置，从那里提高权限不安全。受保护的进程，用管理员身份也不能结束。", "System Monitor’s window has no administrator rights. What needs them is done by a small app installed in Program Files. Reading is done by a service, which only reads. Installing and removing that service and the driver for the CPU temperature, starting and stopping services, changing startup apps for all users, and ending processes of other accounts or of Windows service accounts are done one at a time. Windows asks you first each time, and the small app quits when that one thing is done. With “Read as Administrator” off in Settings, the last three aren’t done either. The extension doesn’t offer “Reopen as Administrator”. Its files are in a place that standard rights can change, so raising rights from there isn’t safe. Protected processes can’t be ended even as administrator.";
    INFO = "诊断信息", "Diagnostic info";
    INFO_WHAT = "回报问题时可以附上。会先让你看到全部文字，确认后才放进剪贴板。", "You can attach this when you report a problem. You see the full text first, and it goes to the clipboard only after you confirm.";
    INFO_COPY = "复制诊断信息", "Copy Diagnostic Info";
    INFO_PROGRAM = "系统监控 {}，Windows 组建 {}，{}", "System Monitor {}, Windows build {}, {}";
    INFO_SETTING = "{}：{}", "{}: {}";
    INFO_LOCKED = "设置：已锁定", "Settings: Locked";
    INFO_HISTORY = "历史记录：{} 笔，共 {}。{}", "History: {} [record|records], {} in total. {}";
    INFO_UNSAVED = "尚未保存的设置：{} 项", "Settings not saved yet: {}";
    INFO_LOG = "诊断记录：{} 个文件，共 {}。最近的事件（时间是 UTC）：", "Diagnostic log: {} [file|files], {} in total. Recent events (times are UTC):";
    INFO_NO_LOG = "诊断记录：无法取得", "Diagnostic log: Unavailable";
    INFO_ASK = "复制以下全部文字？", "Copy All of the Text Below?";
    INFO_ASK_WHAT = "剪贴板会得到和下面完全相同的文字。", "The clipboard gets exactly the text below.";
    INFO_TEXT = "诊断信息全文", "Full diagnostic info";
    INFO_COPIED = "诊断信息已复制", "Diagnostic info copied";
    INFO_NOT_COPIED = "没有复制：剪贴板正被其他程序使用，请再试一次", "Not copied. Another app is using the clipboard. Try again";

    // The history (10).
    HISTORY_PAGE = "历史", "History";
    HISTORY = "历史记录", "History";
    HISTORY_WHAT = "开启后，每分钟把整台电脑的概况保存在这台电脑上：处理器、内存、磁盘、硬件网络接口、显卡和电池的平均值与最大值，以及当时最忙的进程的名称、编号和建立时间。不保存命令行、环境变量、窗口标题、路径、账号、电脑名称、IP 地址、网卡地址、无线网络名称、磁盘序号，也不保存服务和连接。内容没有加密，只有目前的账号可以读取。主窗口开着或最小化时都记录；没有主窗口时，只有后台运行也已开启、而且系统监控正在后台，才继续记录。关闭后立即停止，已有的记录都留着。", "When this is on, an overview of the whole PC is saved on this PC every minute: the average and maximum for the CPU, memory, disks, hardware network interfaces, GPUs, and battery, plus the names, PIDs, and creation times of the busiest processes. It doesn’t save command lines, environment variables, window titles, paths, accounts, the PC name, IP addresses, network adapter addresses, Wi-Fi names, or disk serial numbers, and it doesn’t save services or connections. The data isn’t encrypted, and only your account can read it. Recording goes on while the window is open or minimized. Without a window, it goes on only if running in the background is also on and System Monitor is in the background. Turning this off stops it right away, and what’s recorded stays.";
    HISTORY_OFF = "关闭", "Off";
    HISTORY_ON = "开启", "On";
    HISTORY_WHERE = "放在 {}", "Kept in {}";
    KEEP = "保留范围", "Keep history for";
    KEEP_WHAT = "以实际记录的时间计算，不是日历天数：每天只使用 8 小时的电脑，30 天份约等于 90 个日历天。超出时自动删除最旧的，每次最多 1 小时；要删除更多时会先问你。合计不超过 200 MB，先达到这个上限时，实际能保留的比选择的少。", "Counts the time actually recorded, not calendar days. On a PC used 8 hours a day, 30 days of records cover about 90 calendar days. Beyond that, the oldest records are deleted automatically, up to 1 hour at a time. You’re asked before more is deleted. The total stays within 200 MB, so if that limit comes first, less is kept than you chose.";
    KEEP_7 = "7 天份（168 小时）", "7 days (168 hours)";
    KEEP_30 = "30 天份（720 小时）", "30 days (720 hours)";
    KEEP_90 = "90 天份（2,160 小时）", "90 days (2,160 hours)";
    KEEP_SAVED = "保留范围已改为 {}", "History is now kept for {}";
    KEEP_NOT_SAVED = "保留范围没有改变：{}。没有删除任何记录，需要时请再选一次。", "How long history is kept didn’t change. {}. No records were deleted. If you need to, choose again.";
    KEEP_SUBSTITUTE = "目前用的是默认的保留范围，不是你选的，所以不会自动删除任何记录。选择一个保留范围后才恢复。", "How long to keep history is set to the default, not to something you chose, so no records are deleted automatically. That starts again once you choose.";

    /// How much was recorded.
    HOURS = "{} 小时", "{} [hour|hours]";
    HOURS_MINUTES = "{} 小时 {} 分钟", "{} [hour|hours] {} min";
    DAYS = "{} 天", "{} [day|days]";
    DAYS_HOURS = "{} 天 {} 小时", "{} [day|days] {} [hour|hours]";

    HISTORY_NONE = "还没有历史记录", "No History Yet";
    HISTORY_WHO = "刚才是谁卡住了电脑？", "What Just Slowed Down Your PC?";
    HISTORY_START = "开始记录", "Start Recording";
    HISTORY_ABOUT = "历史记录每分钟保存一笔整台电脑的概况，让你回头查看某个时间的状况和当时最忙的进程。它默认关闭，和效能页的曲线是两份独立的数据。", "History saves an overview of the whole PC every minute, so you can look back at any time and see which processes were busiest. It’s off by default, and separate from the graphs on the Performance page.";
    HISTORY_TO_SETTINGS = "前往设置", "Open Settings";
    HISTORY_FIRST_SOON = "开启后 2 分钟内会出现第一笔", "The first record appears within 2 minutes of turning it on";
    HISTORY_GO = "查看历史", "Show History";
    RECORDS = "正在记录", "Recording";
    RECORDS_NOT = "没有在记录：{}", "Not recording. {}";
    RECORDS_WAIT = "正在记录。有 {} 笔还在内存里等待保存：存放历史记录的磁盘在休眠，或者没有其他程序在使用，系统监控不会为了保存而唤醒它。最多等 60 笔，再多时放弃最旧的。", "Recording. {} [record is|records are] waiting in memory to be saved. The disk that holds your history is asleep, or no other app is using it, and System Monitor won’t wake it just to save. Up to 60 records can wait. After that, the oldest are dropped.";
    STOP_OFF = "历史记录已关闭", "History is off";
    STOP_SETTINGS = "暂时读不到历史记录的设置", "The history settings can’t be read right now";
    STOP_LOCKED = "历史记录已锁定", "History is locked";
    STOP_FULL = "已达到 200 MB 的空间上限，而且现在不能自动删除旧的记录", "The 200 MB limit is reached, and older records can’t be deleted automatically right now";
    STOP_FAILED = "无法保存，{}。每分钟会再试一次，已有的记录不变", "Records can’t be saved. {}. System Monitor tries again every minute, and existing records are unchanged";
    STOP_BUSY = "暂时读不到历史记录，{}。会自动再试，已有的记录不变", "History can’t be read right now. {}. System Monitor keeps trying, and existing records are unchanged";
    HISTORY_IS = "最早 {}，最新 {}；共记录 {}，占用 {}", "Earliest {}, latest {}. {} recorded, using {}";
    HISTORY_STAYS = "已有的 {}都还在，仍然可以查看，也可以在这里清除。", "The {} recorded so far is still here. You can look at it or clear it.";
    HISTORY_SHORT = "空间上限先到：在 200 MB 之内，目前只能保留约 {}，比选择的保留范围少。", "The space limit comes first. Within 200 MB, only about {} can be kept right now, less than you chose.";
    HISTORY_READING = "正在读取历史记录…", "Reading history…";
    HISTORY_BUSY = "暂时读不到历史记录：{}。会自动再试，已有的记录不变。", "History can’t be read right now. {}. System Monitor keeps trying, and existing records are unchanged.";
    HISTORY_BROKEN = "历史记录有损坏或无法辨认的部分，已经锁定：不写入、不删除，也不修改原件。仍能辨认的部分可以查看。可以先不处理，其他功能照常。", "Part of the history is damaged or can’t be read, so it’s locked. Nothing is written, deleted, or changed. You can still look at the readable part. You can also leave this for later. Everything else works as usual.";
    HISTORY_NEWER = "历史记录可能来自较新的版本，已经锁定：不写入、不删除，也不修改原件。仍能辨认的部分可以查看。可以先不处理，其他功能照常。", "The history may come from a newer version, so it’s locked. Nothing is written, deleted, or changed. You can still look at the readable part. You can also leave this for later. Everything else works as usual.";
    HISTORY_LOCKED_NOTICE = "历史记录已锁定，没有在记录。原来的内容没有改变，可以在历史页处理。", "History is locked and isn’t recording. What was there is unchanged. You can sort this out on the History page.";
    HISTORY_STOPPED_NOTICE = "历史记录没有在记录：{}。", "History isn’t recording. {}.";
    HISTORY_GOES_ON = "历史记录已恢复记录", "History is recording again";

    OVER_RANGE = "有较旧的记录超出保留范围，尚未删除。", "Some older records are past the time to keep and haven’t been deleted.";
    OVER_SPACE = "有较旧的记录超出空间上限，尚未删除。", "Some older records are over the space limit and haven’t been deleted.";
    OVER_LARGEST = "最大的保留范围也放不下全部的记录，所以它们继续留着，等你确认。", "Even the longest time to keep doesn’t cover all records, so they stay until you confirm.";
    OVER_LOOK = "查看并确认删除", "Review and Delete…";
    OVER_WIDEN = "改为较大的保留范围：{}", "Keep for Longer: {}";
    OVER_WIDEN_NONE = "改为较大的保留范围", "Keep for Longer";
    OVER_IS_LARGEST = "已经是最大的保留范围", "This is already the longest time";
    OVER_SETTINGS_LOCKED = "设置已锁定，要先在上方的提醒里选择怎么恢复设置", "Settings are locked. First choose in the notice above how to restore them";

    HISTORY_CLEAR = "清除所有历史记录", "Clear All History";
    HISTORY_CLEAR_LOCKED = "历史记录已锁定，不能清除；可以改用“保留原件并重新开始记录”", "History is locked and can’t be cleared. Use “Keep Original and Start Over” instead";
    HISTORY_DELETE_ASK = "删除较旧的历史记录？", "Delete Older History?";
    HISTORY_DELETE_WHAT = "会删除从 {} 到 {} 的记录，共 {}，约 {}。删除后留下 {}。无法复原。", "This deletes the records from {} to {}: {}, about {}. {} will be left. This can’t be undone.";
    HISTORY_DELETE_SETS = "目前用的是默认的保留范围。确认后，会先把 {} 保存为你的选择，保存成功才开始删除。", "How long to keep history is set to the default. When you confirm, {} is first saved as your choice. Deleting starts only after that.";
    HISTORY_DELETE_NARROWS = "确认后，会先把保留范围保存为 {}，保存成功才开始删除。", "When you confirm, the time to keep history is first saved as {}. Deleting starts only after that.";
    HISTORY_DELETE_CONFIRM = "删除较旧的 {}", "Delete Oldest {}";
    HISTORY_CLEAR_ASK = "清除所有历史记录？", "Clear All History?";
    HISTORY_CLEAR_WHAT = "会删除从 {} 到 {} 的所有记录，共 {}，占用 {}。无法复原。确认框开着期间新增的记录会留着。", "This deletes all records from {} to {}: {}, using {}. This can’t be undone. Records added while this question is open are kept.";
    HISTORY_CLEAR_NOT_ORIGINALS = "不包含保留的 {} 份历史记录原件，它们可以在设置页清除。", "This doesn’t include the {} saved history [original|originals], which you can clear on the Settings page.";
    HISTORY_CLEAR_CONFIRM = "清除全部 {}", "Clear All ({})";
    HISTORY_DELETED = "已删除较旧的 {}，留下 {}", "The oldest {} was deleted, and {} is left";
    HISTORY_CLEARED = "历史记录已清除", "History cleared";
    HISTORY_NOTHING_OVER = "现在没有需要删除的记录", "There are no records to delete right now";
    HISTORY_NOTHING = "现在没有历史记录可以清除", "There’s no history to clear right now";
    HISTORY_CHANGED = "没有删除：列出的那一段已经改变。请再查看一次。", "Nothing was deleted. The records you were shown have changed. Review them again.";
    HISTORY_CHANGED_AGAIN = "列出的那一段已经改变，所以没有删除。下面是现在的内容。", "The records you were shown have changed, so nothing was deleted. Here’s what there is now.";
    HISTORY_CHANGED_ORIGINALS = "没有重新开始：保留的原件已经改变。请再选一次。", "Didn’t start over. The saved originals have changed. Choose again.";
    HISTORY_LEFT = "没有全部删除：要删除的还剩 {}，{}。可以再试一次。", "Not everything was deleted. {} is left to delete. {}. You can try again.";
    HISTORY_NOT_LOCKED = "没有删除：历史记录已锁定", "Nothing was deleted. History is locked";
    HISTORY_NOT_BUSY = "没有删除：暂时读不到历史记录，{}", "Nothing was deleted. History can’t be read right now. {}";

    HISTORY_RESTART = "保留原件并重新开始记录", "Keep Original and Start Over";
    HISTORY_RESTART_ASK = "重新开始记录？", "Start Over?";
    HISTORY_RESTART_WHAT = "会先把现在的历史记录原封不动地另外保留，再从空白开始。原件最多留 3 份，所以会删除最旧的一份：{}（{}），无法复原。目前保留的有 {} 份，共 {}。", "Your current history is first kept separately, exactly as it is, and recording starts from empty. Up to 3 originals are kept, so the oldest one is deleted: {} ({}). This can’t be undone. {} [is|are] kept now, {} in total.";
    HISTORY_RESTART_CONFIRM = "删除最旧的一份并重新开始", "Delete Oldest and Start Over";
    HISTORY_RESTART_WHAT_SOME = "会先把现在的历史记录原封不动地另外保留，再从空白开始。原件最多留 3 份，所以会删除最旧的 {} 份：{}（共 {}），无法复原。目前保留的有 {} 份，共 {}。", "Your current history is first kept separately, exactly as it is, and recording starts from empty. Up to 3 originals are kept, so the oldest {} are deleted: {} ({} in total). This can’t be undone. {} [is|are] kept now, {} in total.";
    HISTORY_RESTART_CONFIRM_SOME = "删除最旧的 {} 份并重新开始", "Delete Oldest {} and Start Over";
    HISTORY_RESTARTED = "已经重新开始。原件保留在 {}，大小 {}。", "History started over. The original is kept at {} ({}).";
    HISTORY_RESTARTED_LEFT = "要删除的旧原件没有全部删除，{}。可以在设置里清除。", "Not all of the old originals could be deleted. {}. You can clear them in Settings.";
    HISTORY_NOT_RESTARTED = "没有重新开始：无法另外保留原件。{}。历史记录和已有的原件都没有改变。", "Didn’t start over. The original couldn’t be kept separately. {}. Your history and the saved originals are unchanged.";
    HISTORY_ORIGINALS = "保留的历史记录原件", "Saved history originals";
    HISTORY_ORIGINALS_WHAT = "历史记录损坏或无法辨认时，可以选择另外保留原件再重新开始，最多 3 份。", "If the history is damaged or can’t be read, you can keep the original separately and start over. Up to 3 are kept.";
    HISTORY_ORIGINALS_CLEAR = "清除历史记录原件", "Clear History Originals";
    HISTORY_ORIGINALS_ASK = "清除所有历史记录原件？", "Clear All History Originals?";
    HISTORY_ORIGINALS_CLEAR_WHAT = "会删除以下 {} 份原件，共 {}，无法复原。目前的历史记录不变。", "This deletes the {} [original|originals] below, {} in total, and can’t be undone. Your current history doesn’t change.";
    HISTORY_ORIGINALS_CLEARED = "历史记录原件已清除", "History originals cleared";
    HISTORY_ORIGINALS_NOT = "没有清除历史记录原件：{}", "The history originals weren’t cleared. {}";
    HISTORY_ORIGINALS_LEFT = "还有 {} 份历史记录原件没能删除：{}", "{} history [original|originals] couldn’t be deleted. {}";

    // Looking back.
    HISTORY_ASLEEP = "存放历史记录的磁盘正在休眠。读取会唤醒它。", "The disk that holds your history is asleep. Reading it wakes the disk.";
    HISTORY_WAKE = "仍要读取", "Read Anyway";
    SPAN = "长度", "Length";
    SPAN_HOUR = "1 小时", "1 hour";
    SPAN_DAY = "24 小时", "24 hours";
    SPAN_WEEK = "7 天", "7 days";
    SPAN_ALL = "全部", "All";
    SPAN_WHAT = "以记录的时间计算，从最新一笔往前；7 天是 168 小时", "Counts the time recorded, back from the latest record. 7 days is 168 hours";
    EARLIEST = "最早", "Earliest";
    GO_EARLIER = "更早", "Earlier";
    LATER = "更晚", "Later";
    NEWEST = "最新", "Latest";
    IS_EARLIEST = "已经在最早的位置", "This is already the earliest";
    IS_NEWEST = "已经在最新的位置", "This is already the latest";
    HISTORY_ITEMS = "历史项目", "History items";
    IS_NOT_THERE = "目前没有接上", "not connected now";
    MAYBE_THERE = "还不确定目前有没有接上", "not sure if it’s connected now";
    HISTORY_AVERAGE = "平均值", "Average";
    HISTORY_MOST = "最大值", "Maximum";
    HISTORY_IN_USE = "使用中的内存", "Memory in use";
    HISTORY_READ = "读取", "Read";
    HISTORY_WRITTEN = "写入", "Write";
    HISTORY_CARD_MEMORY = "专用显存", "Dedicated GPU memory";
    HISTORY_CHARGE = "剩余百分比", "Charge left";
    HISTORY_GAP_IS = "斜线是没有数值的时段，不是 0。超过 1 小时的缩成固定宽度。", "Hatching marks time without values, not 0. Gaps longer than 1 hour shrink to a fixed width.";
    HISTORY_MARKS = "竖线顶端的实心方块是重新开机，空心方块是系统时间改变。", "At the top of a vertical line, a solid square marks a restart and an outlined square a change of the system clock.";
    HISTORY_HOW = "这些是过去的记录。点曲线就能看那一分钟谁最忙；也可以用左右方向键一笔一笔看，Home 和 End 到这段范围的两端。", "These are past records. Click a graph to see what was busiest in that minute. You can also go through them one at a time with the Left and Right Arrow keys, and press Home or End to jump to either end of the range.";
    HISTORY_NOT_ALL = "名称里的账号名称、电脑名称和 IP 地址，在保存时就已换成代称。", "Account names, PC names, and IP addresses in process names were replaced by placeholders when they were saved.";
    HISTORY_FROM_TO = "{} 至 {}", "{} to {}";
    /// What there is of a line in what is shown.
    HISTORY_SUMMARY = "平均值最低 {}，最大值最高 {}（{}）", "Lowest average {}, highest maximum {} ({})";
    HISTORY_NO_VALUES = "这段范围没有数值", "No values in this range";
    HISTORY_NO_GAPS = "没有缺口", "no gaps";
    HISTORY_GAPS = "缺口合计 {}", "gaps of {} in total";
    HISTORY_UNSURE = "另有 {} 处缺口长度无法确认", "{} more [gap|gaps] of unknown length";
    LENGTH_UNSURE = "长度无法确认", "unknown length";
    HISTORY_BATTERY = "这段范围最后的电池状态：{}", "Battery at the end of this range: {}";
    HISTORY_BATTERY_ALSO = "期间也出现过：{}", "also seen: {}";
    CHARGE_CHANGED = "这一分钟内改变过", "changed within this minute";
    CHARGE_UNKNOWN = "状态不明", "Unknown";

    TIMELINE = "时间轴", "Timeline";
    TIMELINE_WHAT = "这段范围里的每一段记录与缺口，依记录的先后排列", "Every stretch of records and every gap in this range, in the order recorded";
    TIMELINE_PART = "{} 至 {}，记录 {}", "{} to {}, {} recorded";
    TIMELINE_GAP = "缺口 {}：{}", "Gap of {}: {}";
    TIMELINE_LOST = "无法读取：约 {} 笔", "Unreadable: about {} [record|records]";
    TIMELINE_LOST_ALL = "无法读取", "Unreadable";
    RESTARTED_HERE = "重新开机", "PC restarted";
    CLOCK_SET_HERE = "系统时间改变", "System clock changed";

    TODAY_AT = "今天 {}", "Today {}";
    YESTERDAY_AT = "昨天 {}", "Yesterday {}";
    HISTORY_THEN = "{}，", "{}, ";
    HISTORY_BUSIEST = " 最忙", " was busiest";
    HISTORY_PEAK = "最忙的时刻", "Busiest Moment";
    HISTORY_PEAK_WHAT = "到这段范围里{}最高的那一分钟", "Goes to the minute with the highest value in this range: {}";
    HISTORY_PAST = "过去的记录", "Past records";
    HISTORY_AT = "{}，过去的记录", "{}, past record";
    HISTORY_VALUE = "平均 {}，最大 {}", "average {}, maximum {}";
    HISTORY_SECONDS = "只有 {} 秒有数值", "values for only {} [second|seconds]";
    HISTORY_ALL_SECONDS = "{} 秒都有数值", "values for all {} seconds";
    HISTORY_ONLY = "这一笔只有 {} 秒", "this record covers only {} [second|seconds]";
    HISTORY_OF = "总量 {}", "total {}";
    HISTORY_PARTIAL = "有接口的数值没有计入", "some interfaces weren’t counted";
    HISTORY_GAP = "缺口：{}", "Gap: {}";
    HISTORY_GONE = "选取的那一笔已经删除，所以不再选取任何一笔。", "The selected record was deleted, so none is selected now.";
    WHY_NOT_RUNNING = "系统监控没有在运行", "System Monitor wasn’t running";
    WHY_HISTORY_OFF = "历史记录已关闭", "history was off";
    WHY_SLEPT = "电脑在睡眠", "the PC was asleep";
    WHY_DEVICE_ASLEEP = "设备休眠中", "the device was asleep";
    WHY_NO_VALUE = "无法取得", "unavailable";
    WHY_NOT_SAVED = "无法保存", "couldn’t be saved";
    WHY_NO_SETTINGS = "设置无法读取", "settings couldn’t be read";
    WHY_LOCKED = "历史记录锁定", "history was locked";
    WHY_UNKNOWN = "原因不明", "unknown reason";
    WHY_ABSENT = "无法取得：当时没有接上，或还认不出是哪一个", "not connected at the time, or not identified yet";
    WHY_UNREADABLE = "无法读取", "unreadable";
    WHY_NOT_LOADED = "正在载入…", "Loading…";

    BUSIEST = "当时最忙的进程", "Busiest processes at the time";
    BUSIEST_WHAT = "各项依这一分钟的平均值列出最高的 5 个。只供回顾，不能从这里结束或前往进程。存在时间短于读取间隔（10 秒）的进程可能不出现。", "The top 5 of each kind by their average in this minute. This is for looking back only, so you can’t end or go to a process from here. Processes that lived shorter than the time between readings (10 seconds) may not appear.";
    BUSIEST_PROCESSOR = "处理器", "CPU";
    BUSIEST_MEMORY = "内存（专用工作集）", "Memory (private working set)";
    BUSIEST_MOVED = "读写", "I/O";
    BUSIEST_NONE = "没有可以列出的进程", "No processes to list";
    BUSIEST_UNCOUNTED = "有 {} 个进程没有计入", "{} [process|processes] not counted";
    BUSY_SHORT = "编号 {}，{}", "PID {}, {}";
    BUSY_ONE = "编号 {}，建立于 {}，{}", "PID {}, created {}, {}";
    BUSY_BOOT = "第 {} 次开机", "boot {}";
    BUSY_BOOTS = "开机次序从现有记录里最早的一次算起；这一笔的那次开机始于 {}。", "Boots are counted from the earliest one still on record. The boot of this record began {}.";
    NO_NAME = "名称没有保存", "Name not saved";

    PRIVACY_HISTORY = "历史记录：开启后，每分钟一笔（{}）。内容是处理器、内存、磁盘、硬件网络接口、显卡和电池的平均值、最大值和有数值的秒数，设备的名称，以及处理器、内存、读写各最忙的 5 个进程的名称、编号、建立时间、是哪一次开机和用量。设备另外用一个还原不出序号或网卡地址的数字来认出是不是同一个。名称里的账号名称、电脑名称和 IP 地址在保存前就换成代称；不检查名称里是否写了命令，刚好有时会照原样保存。不保存命令行、环境变量、窗口标题、账号、电脑名称、IP 地址、网卡地址、无线网络名称、磁盘序号、进程的路径、说明和公司，也不保存服务和连接。没有加密。超过你选的保留范围或 200 MB 时，自动删除最旧的，每次最多 1 小时；可以在历史页和设置页全部清除。", "History: when it’s on, one record a minute ({}). It contains averages, maximums, and seconds with values for the CPU, memory, disks, hardware network interfaces, GPUs, and battery, the names of the devices, and, for CPU, memory, and I/O, the names, PIDs, creation times, boots, and usage of the 5 busiest processes of each. Devices are recognized by another number, from which no serial number or adapter address can be recovered. Account names, PC names, and IP addresses in names are replaced by placeholders before saving. Names aren’t checked for commands, so one that happens to contain a command is saved as it is. It doesn’t save command lines, environment variables, window titles, accounts, PC names, IP addresses, network adapter addresses, Wi-Fi names, disk serial numbers, or the paths, descriptions, and companies of processes, and it doesn’t save services or connections. It isn’t encrypted. Past the time you chose or 200 MB, the oldest records are deleted automatically, up to 1 hour at a time. You can clear it all on the History and Settings pages.";
    PRIVACY_HISTORY_KEPT = "历史记录的原件：历史记录损坏或无法辨认、而你选择重新开始时，另外保留的原件，最多 3 份（{}）。可以在设置页全部清除。", "History originals: kept separately when the history is damaged or can’t be read and you choose to start over, up to 3 ({}). You can clear them all on the Settings page.";

    // Privacy.
    PRIVACY_NOTHING_SENT = "不送出任何数据", "Nothing is sent";
    PRIVACY_NOTHING_SENT_WHAT = "系统监控不连接网络、不接受连接、不检查更新，也不把 IP 地址查成名称。插件商店的列表和插件的更新，由 FinalTools 自己联网取得。", "System Monitor doesn’t connect to the network, accept connections, check for updates, or look up names for IP addresses. FinalTools itself goes online for the extension store and extension updates.";
    PRIVACY_WHERE = "数据放在哪里", "Where data is kept";
    PRIVACY_WHERE_WHAT = "全部在这台电脑上，文件夹是 {}（%LOCALAPPDATA% 是你的账号自己的位置）。只有目前的 Windows 账号可以读取；没有加密。用管理员身份的程序仍然可能取得它们。", "Everything is on this PC, in the folder {} (%LOCALAPPDATA% is your account’s own location). Only the current Windows account can read it. It isn’t encrypted. Apps running as administrator may still be able to get it.";
    /// When it is not certain who may read them.
    PRIVACY_WHERE_UNSURE = "全部在这台电脑上，文件夹是 {}（%LOCALAPPDATA% 是你的账号自己的位置）。没能确认只有目前的 Windows 账号可以读取：谁能读取由这个文件夹的权限决定，请检查。没有加密。用管理员身份的程序也可能取得它们。", "Everything is on this PC, in the folder {} (%LOCALAPPDATA% is your account’s own location). It couldn’t be confirmed that only the current Windows account can read it. The folder’s permissions decide who can, so check them. It isn’t encrypted. Apps running as administrator may also be able to get it.";
    PRIVACY_KINDS = "保存哪些数据", "What is saved";
    PRIVACY_SETTINGS = "设置：你在设置页选的值，以及上一份可用的设置（{}）。一直保留，“重置所有设置”会让它回到默认值。不含命令行、账号、电脑名称或 IP 地址。", "Settings: what you choose on the Settings page, and the last working settings ({}). They’re always kept, and “Reset All Settings” returns them to their defaults. They contain no command lines, accounts, PC names, or IP addresses.";
    PRIVACY_FRAME = "窗口状态：大小、位置、是否最大化、上次停留的页面，以及进程页的栏宽（{}）。每次关闭时更新。", "Window state: size, position, whether it’s maximized, the last page you used, and the column widths of the Processes page ({}). Updated each time you close it.";
    PRIVACY_STARTUP = "停用记录：由系统监控停用的启动项的原名、来源、停用时间、停用前后 Windows 保存的启用状态，以及一个用来核对内容有没有改变的摘要（{}）。原名会照样保留，即使里面刚好有账号名称或命令；不含启动命令、路径和文件内容，也不能从摘要还原出来。重新启用后就删除。", "Turn-off record: for each startup app System Monitor turned off, its original name, its source, when it was turned off, the on or off status Windows stored before and after, and a digest used to check whether its content has changed ({}). The original name is kept as it is, even if it happens to contain an account name or a command. It contains no startup commands, paths, or file contents, and none can be recovered from the digest. It’s deleted when you turn the app back on.";
    PRIVACY_LOG = "诊断记录：时间、事件种类和错误代码（{}）。合计不超过 10 MB，超过时先删最旧的；可以在设置页全部清除。", "Diagnostic log: times, kinds of events, and error codes ({}). It takes up to 10 MB, and the oldest entries are deleted first. You can clear it all on the Settings page.";
    PRIVACY_KEPT = "保留的原件：无法辨认的设置和停用记录，各最多 3 份（{}）。可以在设置页全部清除。", "Saved originals: settings and turn-off records that couldn’t be read, up to 3 of each ({}). You can clear them all on the Settings page.";
    PRIVACY_RUNNING = "运行标记：这次运行的两个进程（图标和主窗口）的编号和开始时间，以及打开它们的 FinalTools 的进程编号和开始时间（{}），用来知道上次有没有正常结束。正常关闭时删除。", "Run marker: the PIDs and start times of this run’s two processes (the icon and the window), and the PID and start time of the FinalTools that opened them ({}). It tells whether the last run closed properly, and is deleted when System Monitor closes normally.";
    PRIVACY_CURVES = "效能页的曲线不保存：只在内存里，最多最近 10 分钟，关闭窗口后就没有了；和历史记录是两份独立的数据。", "The graphs on the Performance page aren’t saved. They’re only in memory, cover at most the last 10 minutes, and are gone when you close the window. They’re separate from History.";
    PRIVACY_LINKS = "服务和连接不保存：只在看着的时候读取，消失后没有记录。IP 地址只照样显示，不查询它属于谁，也不查成名称。", "Services and connections aren’t saved. They’re read only while you look at them, and leave no record. IP addresses are only shown as they are, never looked up for an owner or a name.";
    PRIVACY_BACKGROUND = "在后台时：没有开启历史记录时，只有任务栏的图标和快捷键，不读取进程、效能、服务或连接的数据，也不保存任何新的内容。开启历史记录时，每 10 秒读取一次记录需要的数据，每分钟保存一笔。", "In the background: with history off, there’s only the taskbar icon and the shortcut. No data about processes, performance, services, or connections is read, and nothing new is saved. With history on, the data it needs is read every 10 seconds and one record is saved every minute.";
    PRIVACY_HEAT = "用管理员身份读取时，系统监控向自己的小服务读取处理器温度、每条连接收发了多少字节，以及程序的账号和位置。只读字节数和两端的地址，不看传送的内容；别的账号和管理员程序的命令行也不读取。这台电脑上登录的账号都能从服务读到这些。服务不接受指令、不联网，也不写任何文件。", "When reading as administrator, System Monitor gets the CPU temperature, how many bytes each connection sent and received, and the accounts and locations of apps from a small service of its own. The service reads only the number of bytes and the addresses at both ends, never the content. It doesn’t read the command lines of other accounts or of administrator apps either. Every account signed in to this PC can get this from the service. The service takes no commands, doesn’t go online, and writes no files.";
    PRIVACY_KEYS = "键盘：系统监控不监看键盘，也不记录按键。快捷键只向 Windows 登记你选的那一组，由 Windows 在它被按下时通知。选的组合保存在设置里，不写进诊断记录，也不放进诊断信息。", "Keyboard: System Monitor doesn’t watch the keyboard or record keys. It registers only the shortcut you chose with Windows, which tells it when the shortcut is pressed. The shortcut is saved in the settings. It isn’t written to the diagnostic log or included in the diagnostic info.";
    PRIVACY_DELETE = "怎么全部删除", "How to delete everything";
    PRIVACY_DELETE_WHAT = "从 FinalTools 移除系统监控时，会问你要保留还是删除这些数据。也可以随时关闭系统监控，再自己删除上面的文件夹。两种做法都不改变任何启动项：由系统监控停用的，仍然是停用。", "When you remove System Monitor from FinalTools, you’re asked whether to keep or delete this data. You can also quit System Monitor at any time and delete the folder above yourself. Neither changes any startup app: what System Monitor turned off stays off.";
    PRIVACY_CLIPBOARD = "复制与记录", "Copying and recording";
    PRIVACY_CLIPBOARD_WHAT = "一般复制不包含命令行和账号，其他文字里的账号名称、电脑名称和 IP 地址会换成代称。一般复制和历史记录不检查名称等文字里是否写了命令；刚好有时，会照原样保留。要复制命令行，只能用详细资料里的“复制命令行”；要复制连接的远程地址，只能用详细资料里的“复制远程地址”。这两种都不进入 Windows 的剪贴板历史记录，也不同步到其他设备。服务的命令行和执行账号不能复制。", "A normal copy leaves out command lines and accounts, and replaces account names, PC names, and IP addresses in other text with placeholders. Neither a normal copy nor the history checks names and similar text for commands, so one that happens to contain a command is kept as it is. To copy a command line, use “Copy Command Line” in the details. To copy the remote address of a connection, use “Copy Remote Address” in the details. Both are kept out of Windows clipboard history and don’t sync to other devices. The command lines and accounts of services can’t be copied.";

    // The temperature of the processor.
    HEAT = "处理器温度", "CPU temperature";
    HEAT_WHAT = "Windows 不提供处理器温度，要装一个驱动程序才读得到。安装会放进开源的 PawnIO 驱动，由读取服务去问它；服务只在系统监控开着时运行，不接受任何指令，也不联网。移除时只移除这个驱动。", "Windows doesn’t provide the CPU temperature, so a driver is needed to read it. Installing adds the open-source PawnIO driver, which the reading service asks for the temperature. The service runs only while System Monitor is open, takes no commands, and doesn’t go online. Removing takes away only this driver.";
    HEAT_INSTALL = "安装", "Install";
    HEAT_REMOVE = "移除", "Remove";
    HEAT_INSTALLING = "正在安装。请在 Windows 的询问里选择是否允许", "Installing. Choose whether to allow it when Windows asks";
    HEAT_REMOVING = "正在移除。请在 Windows 的询问里选择是否允许", "Removing. Choose whether to allow it when Windows asks";
    HEAT_IMPOSSIBLE = "这台电脑的处理器不支持", "This PC’s CPU isn’t supported";
    HEAT_MISSING = "没有安装", "Not installed";
    HEAT_IS = "已安装，现在 {}", "Installed, {} now";
    HEAT_IS_THERE = "已安装，正在读取", "Installed, reading now";
    HEAT_SILENT = "已安装，但现在读不到：{}", "Installed, but can’t be read now: {}";
    HEAT_INSTALLED = "处理器温度装好了，在效能页的处理器里看得到。", "CPU temperature is installed. You can see it under CPU on the Performance page.";
    HEAT_REMOVED = "PawnIO 驱动移除了，不再显示处理器温度。", "The PawnIO driver was removed, so the CPU temperature is no longer shown.";
    HEAT_OF_OTHERS = "PawnIO 驱动不是系统监控装上的，由装它的程序移除", "System Monitor didn’t install this PawnIO driver. The app that installed it can remove it";
    HEAT_NEEDS_READER = "要先打开“用管理员身份读取”", "Turn on “Read as Administrator” first";
    HEAT_RESTART = "已经完成，重新启动 Windows 之后才完全生效。", "Done. It takes full effect after you restart Windows.";
    HEAT_NOT_INSTALLED = "处理器温度没有装好：{}。其他功能照常使用，随时可以在设置里再装。", "CPU temperature wasn’t installed. {}. Everything else still works, and you can install it in Settings at any time.";
    HEAT_NOT_REMOVED = "处理器温度没有完全移除：{}。", "CPU temperature wasn’t completely removed. {}.";
    HEAT_REFUSED = "Windows 询问时没有允许", "It wasn’t allowed when Windows asked";
    HEAT_NOT_ADMINISTRATOR = "没有管理员权限", "There were no administrator rights";
    HEAT_FILES = "写不进或删不掉它的文件", "Its files couldn’t be written or deleted";
    HEAT_DRIVER = "PawnIO 驱动的安装程序没有成功", "The installer of the PawnIO driver didn’t succeed";
    HEAT_SERVICE = "Windows 不让服务停止或建立", "Windows didn’t let the service be stopped or created";
    HEAT_BUSY = "另一次安装或移除还没有结束", "Another installation or removal is still in progress";
    HEAT_KEPT_DRIVER = "PawnIO 驱动没能移除，可能有别的程序正在用它。先关闭那个程序再试一次；也可以到 Windows 设置的“应用”里移除“{}”", "The PawnIO driver couldn’t be removed. Another app may be using it. Quit that app and try again, or remove “{}” under Apps > Installed apps in Windows Settings";
    HEAT_NOT_RESTORED = "中途失败，而且没能完全恢复成原来的样子。可以再装一次，或在 Windows 设置的“应用”里移除“{}”", "It failed partway, and not everything could be put back as it was. Install again, or remove “{}” under Apps > Installed apps in Windows Settings";
    HEAT_NOT_RESTORED_RESTART = "中途失败，而且没能完全恢复成原来的样子。先重新启动 Windows，PawnIO 驱动才移除得完；之后可以再装一次，或在 Windows 设置的“应用”里移除“{}”", "It failed partway, and not everything could be put back as it was. Restart Windows first, so that the PawnIO driver can be removed completely. Then install again, or remove “{}” under Apps > Installed apps in Windows Settings";
    HEAT_BACK_AT_RESTART = "中途失败，已经恢复成原来的样子，但 PawnIO 驱动要到重新启动 Windows 之后才移除完", "It failed partway and everything was put back as it was, but the PawnIO driver isn’t completely removed until you restart Windows";
    HEAT_UNSURE = "读不到 PawnIO 驱动是否在这台电脑上，所以没有动它", "Can’t tell if the PawnIO driver is on this PC, so it was left alone";
    /// How Windows calls it, among the programs and the services.
    HEAT_PROGRAM = "系统监控的读取服务", "System Monitor Reading Service";
    HEAT_PROGRAM_WHAT = "系统监控开着时，把一般权限读不到的系统数据报给它：处理器温度、每条连接的收发、程序的账号和位置。只读取，没人使用时自己结束。", "While System Monitor is open, gives it the system data that standard rights can’t read: the CPU temperature, the traffic of each connection, and the accounts and locations of apps. It only reads, and stops by itself when nobody uses it.";
    READER = "用管理员身份读取", "Read as Administrator";
    READER_WHAT = "看得到所有程序的账号和位置、准确的网络用量，以及每条连接正在用多少网速。由一个小服务读取，只在系统监控开着时运行；它只读取，不改动任何东西，也不接受任何指令。打开后还可以启动或停止服务、改所有用户的启动项、结束 Windows 的进程，每一次 Windows 都会再问你。", "See the account and location of every app, exact network use, and the speed of each connection. The reading is done by a small service that runs only while System Monitor is open. It only reads, changes nothing, and takes no commands. With this on, you can also start or stop services, change startup apps for all users, and end Windows processes. Windows asks you again each time.";
    READER_ON = "打开", "On";
    READER_TURN_ON = "打开", "Turn On";
    READER_REMOVE = "移除服务", "Remove Service";
    READER_IS_ON = "已打开", "On";
    READER_IS_OFF = "已关闭。只看得到你自己账号的程序，网络是估算", "Off. You see only the apps of your own account, and network use is an estimate";
    READER_IS_OFF_THERE = "已关闭，服务还在这台电脑上，但不会运行", "Off. The service is still on this PC, but won’t run";
    READER_MISSING = "读取服务还没有安装，现在用一般权限读取", "The reading service isn’t installed, so this reads with standard rights for now";
    READER_OLDER = "读取服务是旧版，或无法确认版本。更新前用一般权限读取", "The reading service is an older version, or its version can’t be confirmed. Until it’s updated, this reads with standard rights";
    READER_INSTALLING = "正在安装读取服务。请在 Windows 的询问里选择是否允许", "Installing the reading service. Choose whether to allow it when Windows asks";
    READER_REMOVING = "正在移除读取服务。请在 Windows 的询问里选择是否允许", "Removing the reading service. Choose whether to allow it when Windows asks";
    READER_INSTALLED = "已打开管理员。", "Read as Administrator is on.";
    READER_REMOVED = "读取服务移除了，现在用一般权限读取。", "The reading service was removed. System Monitor now reads with standard rights.";
    READER_NOT = "没有打开管理员：{}。一般权限能读的照常显示，随时可以在设置里打开。", "Read as Administrator wasn’t turned on. {}. What standard rights can read is still shown, and you can turn this on in Settings at any time.";
    READER_NOT_REMOVED = "读取服务没有完全移除：{}。", "The reading service wasn’t completely removed. {}.";
    READER_LATER_SAID = "没有打开管理员，随时可以在设置里打开。", "Read as Administrator wasn’t turned on. You can turn it on in Settings at any time.";
    READER_OFF_SAID = "已关掉管理员。", "Read as Administrator is off.";
    READER_BADGE = "管理员", "Admin";
    READER_BADGE_WHAT = "正在用管理员身份读取，可以在设置里关掉", "Reading as administrator. You can turn this off in Settings";
    READER_NOTE = "打开管理员后，可以看到每条连接正在用多少网速", "Read as administrator to see the speed of each connection";
    READER_ASK = "系统监控会用管理员身份", "System Monitor Reads as Administrator";
    READER_ASK_WHAT = "这样才看得到整台电脑，像任务管理器那样。", "This lets it show the whole PC, as Task Manager does.";
    READER_ALL = "所有程序的数据", "Data of all apps";
    READER_ALL_WHAT = "包括 Windows 自己的，不只是你打开的", "Including those of Windows, not just the ones you opened";
    READER_LINKS = "每条连接的网速", "Speed of each connection";
    READER_LINKS_WHAT = "谁在下载、谁在上传、连到哪里", "What’s downloading, what’s uploading, and where it connects";
    READER_ONLY = "只读取，不改动", "Only reads, changes nothing";
    READER_ONLY_WHAT = "由一个小服务读取，只在系统监控开着时运行，不接受任何指令", "Done by a small service that runs only while System Monitor is open and takes no commands";
    READER_HEAT_WHAT = "会另外装上开源的 PawnIO 驱动，可以不装", "Installs the open-source PawnIO driver. Optional";
    READER_ONCE = "接下来 Windows 会问一次，发布者显示为“未知”。之后打开不再问，设置里随时可以关掉。", "Windows asks once next, and shows the publisher as “Unknown”. It won’t ask when you open System Monitor later, and you can turn this off in Settings at any time.";
    READER_THERE = "读取服务已经在这台电脑上，Windows 不会再问。设置里随时可以关掉。", "The reading service is already on this PC, so Windows won’t ask. You can turn this off in Settings at any time.";
    READER_GO = "继续", "Continue";
    READER_LATER = "先不用", "Not Now";
    READER_OFF = "关闭", "Off";
    READER_ASKED = "问过是否用管理员身份读取", "Asked about reading as administrator";
    READER_ASKED_NOT = "还没有", "Not yet";
    READER_ASKED_YES = "问过了", "Yes";

    // As the plug-in is removed.
    REMOVE_TITLE = "移除系统监控", "Remove System Monitor";
    REMOVE_READING = "正在读取停用记录", "Reading the turn-off record";
    REMOVE_STAY_OFF = "下面 {} 个启动项由系统监控停用，移除之后会维持停用。目前还在的，可以在 Windows 设置里“应用”的“启动”页面重新启用；也可以先取消移除，在系统监控里启用。", "System Monitor turned off the {} startup [app|apps] below, and [it stays|they stay] off after you remove it. To turn on what’s still there, go to Apps > Startup in Windows Settings. You can also cancel and turn [it|them] on in System Monitor first.";
    REMOVE_LIST = "会维持停用的启动项", "Startup apps that stay off";
    REMOVE_GONE = "目前不存在，重新建立后可能仍是停用", "Doesn’t exist now, and may still be off if it’s created again";
    REMOVE_UNKNOWN = "暂时无法确认它是否还在", "Can’t tell right now if it’s still there";
    REMOVE_UNSURE = "读不到它目前的启用状态", "Its current status can’t be read";
    REMOVE_HAS_MORE = "停用记录读不到、无法辨认，或有不认得的部分，所以可能还有由系统监控停用但这里列不出来的启动项。可以在 Windows 设置里“应用”的“启动”页面查看。", "The turn-off record can’t be read or has parts that aren’t recognized, so System Monitor may have turned off more startup apps than are listed here. You can check under Apps > Startup in Windows Settings.";
    REMOVE_DATA = "你的数据", "Your data";
    REMOVE_KEEP = "保留数据", "Keep Data";
    REMOVE_KEEP_WHAT = "留在 {}，重新安装后可以继续使用", "Stays in {}, ready for when you install it again";
    REMOVE_DELETE = "删除数据", "Delete Data";
    REMOVE_DELETE_WHAT = "删除目前 Windows 账号的设置、窗口状态、停用记录、历史记录、诊断记录和保留的原件，无法复原", "Deletes this Windows account’s settings, window state, turn-off record, history, diagnostic log, and saved originals. This can’t be undone";
    REMOVE_OTHERS = "两种选择都不改变任何启动项。这台电脑如果有其他账号，它们也可能有由系统监控停用的启动项和自己的数据；这里没有列出，也不会删除。", "Neither choice changes any startup app. Other accounts on this PC may also have data of their own and startup apps that System Monitor turned off. They aren’t listed here and won’t be deleted.";
    REMOVE = "移除", "Remove";
    REMOVE_DELETING = "正在删除数据", "Deleting data";
    REMOVE_HEAT = "读取服务和随它装上的 PawnIO 驱动会一起移除，Windows 会问你是否允许。驱动如果不是随它装上的，会留着。", "The reading service is removed too, along with the PawnIO driver if the service brought it. Windows asks whether you allow it. A driver that came from elsewhere stays.";
    REMOVE_HEAT_GOING = "正在移除读取服务。请在 Windows 的询问里选择是否允许", "Removing the reading service. Choose whether to allow it when Windows asks";
    REMOVE_HEAT_LEFT = "读取服务还没有移除", "The reading service wasn’t removed";
    REMOVE_HEAT_LEFT_WHAT = "{}。可以再试一次；也可以先移除系统监控，之后在 Windows 设置的“应用”里移除“{}”。它留着时不会自己运行。", "{}. You can try again. You can also remove System Monitor now, and “{}” later under Apps > Installed apps in Windows Settings. While it’s still there, it doesn’t run by itself.";
    REMOVE_HEAT_AGAIN = "再试一次", "Try Again";
    REMOVE_ANYWAY = "照样移除系统监控", "Remove System Monitor Anyway";
    REMOVE_LEFT = "有数据没能删除", "Some data couldn’t be deleted";
    REMOVE_LEFT_WHAT = "系统监控会照常移除，但还有 {} 项留在 {}。其中可能有不是系统监控建立的文件，请看过之后自己删除：", "System Monitor is still removed, but {} [item is|items are] left in {}. Some files may not be from System Monitor, so check before you delete anything yourself:";
    REMOVE_LEFT_MORE = "还有 {} 项", "{} more [item|items]";
    REMOVE_LEFT_UNSURE = "其中有文件夹读不完整，或连到了别的位置，所以里面可能还有没列出的文件。连到别处的文件夹没有进去删除。", "Some folders couldn’t be read completely or link to another location, so they may hold files that aren’t listed. Nothing was deleted inside linked folders.";
    DONE = "完成", "Done";
    REMOVE_OPEN = "系统监控还开着，所以没有移除。请先关闭它的窗口，再移除一次。", "System Monitor wasn’t removed because it’s still open. Close its window, then remove it again.";

    // Before there is a window.
    TOO_OLD = "系统监控需要 Windows 11 24H2（组建 26100）或更新的版本。这台电脑是组建 {}，所以没有打开，也没有留下任何数据。", "System Monitor needs Windows 11 24H2 (build 26100) or later. This PC has build {}, so it didn’t open and left no data behind.";
    NO_PLACE = "Windows 没有给出存放数据的位置，所以没有打开。请重新登录 Windows 后再试。", "Windows didn’t give a place to keep data, so System Monitor didn’t open. Sign in to Windows again, then try again.";
    OPEN_ALREADY = "系统监控已经打开，但没能让它的窗口来到前面。请从任务栏切换过去。", "System Monitor is already open, but its window couldn’t be brought to the front. Switch to it from the taskbar.";
    NO_WINDOW = "没能打开窗口，请更新显卡驱动后再试。已保存的设置没有改变。", "The window couldn’t be opened. Update your graphics driver, then try again. Your saved settings are unchanged.";
    NOT_X64 = "系统监控只支持 x64 的电脑，所以没有打开，也没有留下任何数据。", "System Monitor works only on x64 PCs, so it didn’t open and left no data behind.";
}

/// Said only in the build for tests.
#[cfg(feature = "trial")]
pub mod trial {
    use super::Word;

    words! {
        MADE_CARD = "示例独立显卡", "Example Discrete GPU";
        MADE_BUILT_IN = "示例内置显卡", "Example Integrated GPU";
        MADE_DISPLAY = "示例显示器 27", "Example Display 27";
        MADE_NETWORK = "示例有线网卡", "Example Ethernet Adapter";
        TRIAL = "测试", "Test";
        TRIAL_SOURCE = "测试来源", "Test source";
        TRIAL_COUNT = "第 {} 次读取", "Reading {}";
        TRIAL_ADMINISTRATOR_WHAT = "这项测试数据需要管理员身份才能读取。插件版不提供提高权限，说明在“关于”页。", "Reading this test data needs administrator rights. The extension doesn’t offer to raise them. See About for details.";
        TRIAL_REFUSED = "被 Windows 拒绝", "Denied by Windows";
        TRIAL_REFUSED_WHAT = "已经是管理员身份，但 Windows 仍然拒绝读取这项测试数据。", "Windows denied reading this test data even to an administrator.";

        ALL_VALUES = "测试数据", "Test data";
        ALL_READ = "{} 毫秒前读取", "Read {} ms ago";
        ALL_WHOLE = "整机", "Whole PC";
        ALL_PROCESSOR = "处理器", "CPU";
        ALL_PROCESSORS = "各逻辑处理器（%）", "Logical processors (%)";
        ALL_TOTAL = "内存总量", "Total memory";
        ALL_AVAILABLE = "可用内存", "Available memory";
        ALL_USED = "使用中的内存", "Memory in use";
        ALL_COMMITTED = "已提交", "Committed";
        ALL_LIMIT = "提交上限", "Commit limit";
        ALL_BATTERY = "电池", "Battery";
        ALL_DISKS = "磁盘和磁盘区", "Disks and volumes";
        ALL_DISK = "磁盘", "Disk";
        ALL_NETWORK = "网络", "Network";
        ALL_HARDWARE = "硬件接口", "Hardware interface";
        ALL_VIRTUAL = "虚拟接口（不计入合计）", "Virtual interface (not in the total)";
        ALL_SUM = "合计（接收、发送）", "Total (receive, send)";
        ALL_CARDS = "显卡", "GPUs";
        ALL_CARD = "显卡 {}", "GPU {}";
        ALL_CHOSEN = "选取的进程", "Selected process";
        ALL_NONE = "没有选取进程", "No process selected";
        ALL_ENDED = "已结束", "Ended";
        ALL_ID = "编号、建立时间、序号", "PID, creation time, sequence number";
        ALL_NAME = "名称", "Name";
        ALL_TITLE = "窗口标题", "Window title";
        ALL_PARENT = "父进程", "Parent process";
        ALL_PATH = "路径", "Path";
        ALL_COMMAND = "命令行", "Command line";
        ALL_ACCOUNT = "账号", "Account";
        ALL_INTEGRITY = "完整性", "Integrity";
        ALL_CRITICAL = "系统关键进程", "Critical system process";
        ALL_THREADS = "线程数", "Threads";
        ALL_DESCRIPTION = "说明（未经验证）", "Description (not verified)";
        ALL_COMPANY = "公司（未经验证）", "Company (not verified)";
        ALL_VERSION = "版本（未经验证）", "Version (not verified)";
        ALL_RATES = "处理器、专用工作集、读写、显卡", "CPU, private working set, I/O, GPU";
        ALL_PROCESSES = "进程", "Processes";
        ALL_COUNT = "共 {} 个", "{} in total";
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
            let marked = pseudo(word.zh);
            assert!(marked.starts_with('［') && marked.ends_with('］'));
            assert_eq!(marked.matches("{}").count(), word.zh.matches("{}").count());
            let (long, short) = (marked.chars().count(), word.zh.chars().count());
            assert!(long * 2 >= short * 3, "{marked}");
        }
    }

    #[test]
    fn the_english_has_the_same_places_and_no_chinese() {
        let all = ALL.iter();
        #[cfg(feature = "trial")]
        let all = all.chain(trial::ALL);
        for Word { zh, en } in all {
            assert!(!lang::has_chinese(en), "{en}");
            let places = |text: &str| text.matches("{}").count();
            assert_eq!(places(zh), places(en), "{en}");
            let choices = en.matches('[').count();
            assert_eq!(choices, en.matches(']').count(), "{en}");
            assert_eq!(choices, en.matches('|').count(), "{en}");
            assert!(choices == 0 || places(en) > 0, "{en}");
            assert!(!zh.contains(['[', ']']), "{zh}");
        }
    }

    #[test]
    fn english_goes_with_the_number_before_it() {
        lang::with(lang::Lang::En, || {
            assert_eq!(COUNT_ALL.with(&["1"]), "1 process");
            assert_eq!(COUNT_ALL.with(&["12"]), "12 processes");
            assert_eq!(COUNT_FOUND.with(&["1", "12"]), "1 of 12 processes");
            assert_eq!(
                END_STILL.with(&["1"]),
                "1 more was already asked to end and is still stopping, so it isn’t included."
            );
            assert_eq!(UP_DAYS.with(&["1", "5"]), "1 day, 5 hours");
            assert_eq!(IS.with(&["a[b|c]", "1"]), "a[b|c]: 1", "a part is text");
        });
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
