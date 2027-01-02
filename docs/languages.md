# 界面文字：英文和简体中文

每个插件的每一句话都有英文和简体中文。界面跟着 FinalTools 的语言走：FinalTools 是中文就显示中文，是其他任何语言都显示英文。**只有中文的插件不能合并**，`crates/lang/tests/every_text.rs` 会找出来。

## 怎么写

用 `crates/lang`，两种语言写在一起，漏一种编译不过：

```rust
use lang::{tr, trf, Text};

const MUTE: Text = Text::new("静音", "Mute");                        // 常量；用的时候 MUTE.s()、MUTE.into()
tr!("没有匹配的应用", "No matching apps")                            // &'static str
trf!("「{name}」已经静音了", "“{name}” is already muted")            // 里面有值，得到 String
trf!(zh: ("共 {n} 个应用"), en: ("{}", lang::count(n, "app", "apps")))  // 两种语言要的值不同
```

- 语言从宿主来：`Plugin::started` 里 `lang::told(&host.language())`；`Plugin::language` 里先 `lang::told(language)`，再把开着的面板、设置页、长条、输入栏的圆环、窗口重新送一次或重画。
- **不要把翻译好的字存起来。** 语言随时会换。状态、错误、缓存里存的是「什么事」（枚举、编号），要显示时才变成字。写进文件的、当作 key 比较的、交给别的程序的，都不跟语言走；已经存在用户电脑上的中文值（例如默认文件夹名）要继续认得。
- 显示得比说出来的那一刻久的话（失败的原因、别的线程报回来的结果），不要存成 `String`：存它说的是什么，画的时候再说；做不到就存 `lang::Spoken::of(|| …)`，两种语言都在里面。
- 插件自己再启动的程序（工作进程、独立窗口）要知道语言：`command.env(lang::VARIABLE, lang::tag())`，那个程序一开始先调用 `lang::inherit()`。插件和它启动的是同一个程序时，只在后者的分支里调用，插件自己的语言从宿主来；提升权限启动的拿不到环境变量，改用参数。
- 一句话不要用两段拼起来：英文的语序和中文不同，整句写成一对。句子之间用 `lang::gap()`，列表用 `lang::comma()`。
- 有数量的用 `lang::count(n, "file", "files")`，它会分单复数、加千位逗号。日期、时长、「万」「亿」也要换成英文的写法：`Jan 3`、`2 min 5 sec`、`1.2M`。
- 用户打的字（关键字、命令）两种语言都认，不管界面是哪一种。
- 确实只有一种语言的字（用户会打的字、资料表、别的网站的字），在它上面写明原因，检查就会略过到下一个空行为止：`// One language: what may be typed.`。整个文件都是资料就在文件开头写 `//! One language: …`。这不是用来跳过还没翻译的字的。
- 测试照旧检查中文。每个插件至少有一个测试用 `lang::with(Lang::En, || …)` 走一遍主要画面，用 `lang::has_chinese` 确认里面没有中文字（面板可以直接查 `format!("{tree:?}")`），再核对几句有数量的。

检查一个插件：

```sh
LANG_CRATE=volume cargo test -q -p lang --test every_text
```

## 英文怎么写

照 FinalTools 的 [`docs/english-style.md`](https://github.com/finalseries/FinalTools/blob/main/docs/english-style.md)，它依据 Apple 的 Style Guide 和 Human Interface Guidelines。重点：

| 哪种文字 | 写法 | 例子 |
| --- | --- | --- |
| 按钮、菜单、命令、页面和窗口标题、功能名 | 每个主要单词大写，动词开头，没有句号 | `Export Backup…`、`Move to Recycle Bin` |
| 设置项、开关、页内小标题、说明、占位文字、状态 | 只有第一个词大写 | `Start with Windows`、`Search games` |
| 完整的句子 | 有句号；短提示的最后一句不加 | `Another app is using {}.` |

- 说同一件事，用英文自己的说法，不要逐字翻。能短就短：按钮一到三个词。
- 先说发生了什么，再说怎么办。不怪用户，不说 *we*、*please*、*sorry*、*oops*，不用感叹号，不用 *successfully*。
- 不能撤销的要说出来，按钮写动作（`Delete Permanently`），不写 *OK*、*Yes*。
- 用缩写和弯引号：`couldn’t`、`isn’t`、`“{name}”`。列举时最后一个 *and* 前面有逗号。省略号是 `…`。范围用 `–`。
- `…` 结尾的命令表示按了还要再选什么；正在做的事也用它：`Downloading…`。
- 开关写「什么是开的」（`Show lyrics`），不写动作（`Turn On`）。
- 数值和单位之间空一格：`12 GB`、`45 °C`、`3 min`；百分号不空：`40%`。

| 写 | 不写 |
| --- | --- |
| app | program、application、software |
| quit、close（窗口） | exit、kill、terminate（系统监控里结束进程是 `End Process`） |
| turn on、turn off；On、Off | enable、disable |
| choose（命令、选项）、select（清单里的东西） | pick |
| couldn’t … | failed to …、error、unable to |
| Try again. | Please retry |
| sign in、sign out | log in、login |
| display | monitor、screen（显示器） |
| image（文件）、photo（相机拍的） | picture |
| folder | directory |
| PC、this PC | computer、machine |
| Recycle Bin、File Explorer、Settings、Start menu | 直译 |
| extension | plug-in、plugin |
| launcher | input window、输入窗 |
| press（按键）、click（鼠标）、drag | hit、tap |
| delete（没了）、remove（只是拿掉） | 两个混用 |
| shortcut | hotkey、key combination |
| pin、unpin | stick |
| Cancel、Done、Save、Open、Copy、Back、Next、Previous、Settings、Learn More | OK（能写动作时） |

## 插件的英文名

| id | 中文 | 英文 |
| --- | --- | --- |
| activity-stats | 活动统计 | Activity Stats |
| aiquota | AI 额度 | AI Usage |
| convert | 格式转换 | File Converter |
| currency | 汇率换算 | Currency |
| dictionary | 翻译 | Translate |
| disk-health | 硬盘健康 | Disk Health |
| disk-space | 磁盘空间 | Disk Space |
| display | 显示器亮度 | Display Brightness |
| editor | 文件编辑器 | File Editor |
| gemini | 问 AI | Ask AI |
| history | 浏览历史 | Browser History |
| homeassistant | Home Assistant | Home Assistant |
| imagegen | AI 生图 | AI Images |
| input-check | 键鼠手柄检测 | Input Test |
| localsend | LocalSend 互传 | LocalSend Transfer |
| media-editor | 图片与视频编辑 | Image & Video Editor |
| netspeed | 网络诊断 | Network Diagnostics |
| preview | 文件预览 | File Preview |
| quick-ring | 快捷圆环 | Quick Ring |
| quick-switches | 快捷开关 | Quick Switches |
| retro | 复古游戏 | Retro Games |
| roon | 音乐 | Music |
| sendlink | 发链接 | Send Link |
| storyboard | 分镜速写板 | Storyboard |
| system-monitor | 系统监控 | System Monitor |
| tinyimg | TinyImg | TinyImg |
| volume | 音量 | Volume |
