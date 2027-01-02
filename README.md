# FinalTools 插件

[FinalTools](https://github.com/finalseries/FinalTools) 的官方插件商店。

- 插件是 Windows 程序，用 Rust 编写，各自在自己的进程里运行，面板由 FinalTools 绘制。**插件以你的身份运行，可以访问你的文件、网络和其他程序。请只安装你信任的插件。**
- 商店里的程序由 GitHub 的机器从本仓库合并后的源码编译，每个包都有可以查证的来源证明（`gh attestation verify <包> --repo finalseries/FinalTools-plugins`）。
- `index.json` 是商店的索引，用 FinalTools 的发布密钥签名；FinalTools 只安装签名与 SHA-256 都验证通过的插件。
- 上架方式：对本仓库开 Pull Request，经审核合并后发布。

插件格式见 FinalTools 仓库的 `docs/08-plugins/design.md` 与 `native.md`；本仓库的索引与插件包格式、发布步骤见 [`docs/store.md`](docs/store.md)。

## 仓库布局

```
plugins/<id>/        每个插件一个 crate：plugin.json、icon.png、src/、README.md
plugins/<id>/store/  它在商店里的介绍（store.json）与截图
crates/              插件用的库（tinyimg-core：纯 Rust 图片压缩；shown-pictures：记住宿主还留着哪些图片，不见的重新送；safe-read：在单独的进程里安全地读取文件；drag-ring：在鼠标旁出现的圆环，按住 Ctrl 拖文件时，或按住一个键时；ring-link：让一个插件的圆环把文件交给另一个插件；file-menu 和 file-menu-shell：资源管理器的右键菜单，后者是资源管理器加载的小 DLL，程序运行时才有；explorer-trigger：在文件资源管理器里按空白键，和跟着选取；preview-window：预览窗口；preview-archive：预览里的压缩文件：只读目录，列出里面有什么；preview-image：预览里的图片：解码、缩放与复制；preview-markdown：预览里的 Markdown：在读文件的进程里拆成标题、段落、表格等，判断链接与图片指向哪里，在窗口里排版；preview-media：预览里的影片与声音，用系统自己的解码器播放；preview-pdf：预览里的 PDF：找出每一页，请 Windows 画，上下连着显示；preview-text：预览里的文本与代码：判断编码、分行、上色；convert-core：图片与 PDF 互转，压缩、缩小、旋转图片，清除拍摄信息，识别图片里的文字，去除纯色背景，多个文件合成一个 PDF，把 PDF 拆成单页，Word、Markdown 和 TXT 互转，用 FFmpeg 转视频和音频；documents：不用窗口的 Word、Markdown 和文本：读、改、写成别的格式，文件编辑器和格式转换共用；lang：界面上的每句话的英文和简体中文写在一起，并检查有没有漏掉英文；line-field：窗口里的单行输入框；own-window：有面板又有自己窗口的插件共用的部分）
vendor/              从 FinalTools 原样复制的插件 SDK 与宿主（来源见 SOURCE.md，用 tools/vendor.sh 更新）
tools/store/         ft-store：打包、校验插件包，检查商店内容，生成 index.json（不签名）
tools/run/           测试用：把插件的程序交给 FinalTools 自己的宿主运行，也导出商店截图要的面板
tools/shots.ps1      拍商店截图；tools/shots/samples 是截图里的封面与图标
tools/pack.sh        编译并打包所有插件；tools/publish.ps1 发布 CI 编出的包（所有者用）
store/               商店首页上不属于某个插件的内容：FinalTools 自己的新功能与专题（front.json）
testdata/            生成的测试图片与生成脚本
```

## 插件

| 插件 | 说明 |
| --- | --- |
| [AI 额度](plugins/aiquota/) | 在输入栏直接看到 Claude、ChatGPT、Grok、Gemini、Antigravity、OpenCode 订阅还剩多少额度；由你电脑上已登录的命令行程序查询，不读取登录信息；Gemini 在面板里登录一次 Google，OpenCode 贴上密钥 |
| [AI 生图](plugins/imagegen/) | 独立窗口：打一句话就画一张，点图接着改，每一步都留在画布上；用你自己的 ChatGPT 订阅（装了 Codex 就直接用它的登录）、OpenAI 密钥或 Gemini 密钥（Nano Banana）；有图库、自动改写提示词、只改一处和透明背景 |
| [音乐](plugins/roon/) | 不打开 Roon 也能看正在播放的歌曲，搜索并播放，暂停、切歌、随机、循环，切换区域，调音量；正在播放的音乐就在 FinalTools 输入框上方，可以显示歌词；可以设全局快捷键，不打开窗口就暂停和切歌；需要局域网里有 Roon Server。没有 Roon 时可以把来源换成 YouTube，有 MV 就放 MV |
| [TinyImg](plugins/tinyimg/) | 本机压缩 PNG、JPG、WebP；可选用你自己的密钥使用 Tinify 压缩服务 |
| [音量](plugins/volume/) | 分别调整播放设备和每个应用的音量，一键静音 |
| [问 AI](plugins/gemini/) | 打一句话，直接在面板里看 Claude、ChatGPT 或 Grok 边写边答，用你电脑上已登录的命令行程序，不用密钥；也可以发到 Gemini 等的应用或网页，或用你自己的 API 密钥 |
| [显示器亮度](plugins/display/) | 调整显示器的亮度、刷新率和 HDR，查看型号和规格，一键关闭屏幕；多个显示器可以一起调亮或调暗 |
| [浏览历史](plugins/history/) | 一次搜索所有浏览器的历史记录，每个网页带着自己网站的图标，用默认浏览器打开；只读取，不联网 |
| [汇率换算](plugins/currency/) | 打「100 usd」就看到等于多少人民币和其他常用货币，按 Enter 复制，也能看走势和加密货币；常用货币、换算和大走势图都在面板里；每日参考汇率，金额只在本机计算 |
| [文件编辑器](plugins/editor/) | 改 Word、PDF、Markdown 和 .txt 等文本文件；PDF 能改原有的字、高亮、加字、签名、调整页面；可以导出成 Word、PDF、Markdown、网页或纯文本；没改过的内容原样保留，不联网；有自己的窗口 |
| [LocalSend 互传](plugins/localsend/) | 和同一个局域网里的手机、平板、电脑互传文件、文件夹和文字，对方装 LocalSend 就行；收文件前会先问你，不经过互联网 |
| [Home Assistant](plugins/homeassistant/) | 打「ha 客厅灯」按 Enter 就开关你家的设备；按区域看全家的设备和传感器，都在面板里；在浏览器里登录，只连接你自己的 Home Assistant |
| [键鼠手柄检测](plugins/input-check/) | 碰一下就知道键盘、鼠标、手柄有没有毛病：按键没反应、按一次出两次、滚轮往回跳、摇杆漂移，还有回报率、扳机、震动和电量；就在面板里，打开就锁定，按住 Esc 两秒解锁；只在锁定时检测，不记录内容，不联网 |
| [复古游戏](plugins/retro/) | 在面板里玩你自己的 GBA、GB、GBC 游戏：拖进来就是一面照片墙，回车从上次停下的地方继续，能倒回最近一分钟，键盘和手柄都行；PSP、PS2 等其他主机的游戏也在同一面墙上，用你电脑上的模拟器打开；GBA 游戏可以和远方的朋友两个人联机；不带游戏，不联机时不连网络 |
| [分镜速写板](plugins/storyboard/) | 用数位笔画分镜，一次画一格；写好秒数就能播放，可以录对白、加音效和配乐；存成 PDF、打印，或把线稿和提示词交给 AI |
| [格式转换](plugins/convert/) | 图片和 PDF 互转，HEIC、WebP、RAW 转 JPG，多个文件合成一个 PDF，视频和音频互转，Word、Markdown 和 TXT 互转；按住 Ctrl 拖文件，在鼠标旁的圆环上选格式；右键菜单里有压缩、调整尺寸、旋转、文字识别、去除纯色背景和取色器；只在第一次处理视频、音频，或转成 WebP、AVIF 时，问过才下载 FFmpeg |
| [快捷圆环](plugins/quick-ring/) | 连按两下 Ctrl 并按住，鼠标旁出现圆环，往应用的方向甩一下鼠标，松开就打开；最多 8 个应用、游戏、文件夹或文件；装了格式转换，按住 Ctrl 拖文件也用它选格式 |
| [快捷开关](plugins/quick-switches/) | 打开就能按的系统开关：让电脑保持唤醒，到时间自动关闭，打 45 就是 45 分钟；切换浅色和深色外观；一键静音全部麦克风 |
| [翻译](plugins/dictionary/) | 复制一句话再打开 FinalTools，按 Enter 就翻译，外文译成中文，中文译成英文、日语或你选的语言，三种语气选一个贴回原处；用你电脑上登录的 Claude、ChatGPT 或 Grok，或自己的 API 密钥；复制或打「tr ubiquitous」查一个英文或日语词的意思、读音和例句，常用词在本机查，断网也能用，例句和新词会连到有道词典；可以收藏，导出成 CSV |
| [网络诊断](plugins/netspeed/) | 测下载、上传速度和延迟，也检查线路卡在哪一段；连接 Cloudflare 的测速服务器，按了才开始 |
| [磁盘空间](plugins/disk-space/) | 看看是什么占满了硬盘：用环形图和列表按大小列出一个盘或文件夹里的东西，一层一层点进去，不要的移到回收站；系统和程序的文件夹有保护；不需要管理员权限，不联网 |
| [硬盘健康](plugins/disk-health/) | 看看硬盘快坏了没有：已用寿命、温度、读写量和错误，说明有没有问题、该怎么办；支持直接装在电脑里的 NVMe 和 SATA 硬盘，机械硬盘会看有没有坏扇区；不需要管理员权限，不联网 |
| [系统监控](plugins/system-monitor/) | 看看这台电脑在忙什么：进程的分组、列表和树状，结束进程前一定先问；处理器、内存、磁盘、网络和显卡的曲线；启动项、服务和网络连接；可以每分钟记一笔，回头看某个时间是谁在忙；有自己的窗口，默认用管理员身份读取（可以关掉），不联网 |
| [活动统计](plugins/activity-stats/)（还没上架） | 看看你每天用了多久电脑、敲了多少次键：只记次数和时长，不记你输入了什么；同意之前什么都不记，随时可以暂停；有自己的窗口，不需要管理员权限，不联网 |
| [图片与视频编辑](plugins/media-editor/) | 把截图和照片改一下就能发出去：裁剪、旋转、画笔、箭头、方框、文字，用实色或马赛克盖住不想给人看的地方，再改尺寸；按 Ctrl+V 贴上就能改，原来的文件不变，不带拍摄地点，不联网；剪视频随后加上；有自己的窗口 |
| [发链接](plugins/sendlink/)（还没上架） | 把文件变成一条链接，对方用浏览器就能下载；用 FinalTools 账号发，断线后自动接着传，关掉面板也会传完 |

## 上架要求

| | |
| --- | --- |
| 界面 | 面板能显示的就用面板，不要自带一套界面框架开窗口 |
| 后台 | 功能真的需要才常驻，闲置时独占内存不超过 10 MB |
| 行为 | 收到结束就结束，不留下任何进程，在各种显示缩放下都正确 |
| 名称和图标 | `build.rs` 调用 `program_about::embed()`，把 `plugin.json` 的名称和 `icon.png` 写进程序，音量合成器和任务管理器才认得出是谁；没写的打不了包 |
| 依赖 | 依赖和插件有一样的权限。新增的依赖要在 PR 里逐个说明 |
| 自有版本 | FinalTools 可以不收某个插件，改为提供自己独立写的版本，但不会使用你提交的代码 |

## 开发

需要 64 位 Windows 与稳定版 Rust（最低 1.100）。C 运行库会静态链接进插件（`.cargo/config.toml`）。

```sh
cargo test -p <crate> --lib            # 逻辑测试
cargo test -p <插件> --test host       # 编译发行版程序，用 FinalTools 自己的宿主运行
cargo clippy --all-targets -- -D warnings
cargo deny check                       # 许可证与来源（deny.toml 与 FinalTools 相同）
```

反复调试宿主交互时，可先用 Cargo 为集成测试编好的程序，省去另一次发行版编译。在 PowerShell 中用子进程限定开关的作用范围：

```powershell
cmd /c "set FT_QUICK_HOST=1&& cargo test --locked -p currency --test host -- --nocapture"
```

把 `currency` 换成要调试的插件。调试版的速度、内存占用和断言与发行版不同。改动消息、请求或宿主后，提交前仍要在不开此开关的情况下跑上面的宿主测试。设置了 `CI` 时始终编译发行版。

插件里不能有 git 依赖；新的依赖要在 `deny.toml` 的许可证允许清单内。

## 许可证

除各插件目录另有说明外，本仓库以 Apache-2.0 许可证发布，见 `LICENSE-APACHE`；再分发时请保留 `NOTICE` 里的署名。
