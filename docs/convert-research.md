# 格式转换插件：Filee 可行性研究（2026-12-30）

状态：**只做了研究，还没写代码**。目标是把 [Filee](https://github.com/KnifeLemon/Filee) 的用法做成 FinalTools 插件：按住一个键拖文件，光标旁出现一圈格式，放到哪格就转成哪种。

依据：Filee 2.8.0 的源码（提交 `671d5198`）与官方便携版实测；本仓库 `6290834d`；FinalTools `281fce82`。没有验证的都标「未验证」。

## 结论

能做，但不是搬过来，是**用 Rust 重写它的用法，只做常用格式**。

- Filee 是 C#／.NET 10，约 27.5 万行，其中转换引擎 17 万行。它不能放进插件包：便携版 zip 180 MB、解开 366 MB，我们的上限是整包 64 MiB、解开 96 MiB。
- 值得学的是操作方式。常用格式的转换，我们的预览、TinyImg、编辑器里已有不少现成代码。
- 影片和声音用 FFmpeg，第一次用到时才下载，和音乐插件下载 yt-dlp 是同一个做法。
- Word → PDF 先不做：Filee 自己的中文排版问题还没解决（见下）。

## Filee 是什么

| | |
| --- | --- |
| 许可证 | MIT，可以参考和移植，要保留署名 |
| 热度 | 2026-09-29 建库，40,955 颗星；2.8.0 的 Windows 安装包一周下载约 9 万次 |
| 操作 | 按住 Ctrl 拖文件，光标旁出现圆环；Tab 或滚轮翻到背面；放在中间取消 |
| 其他入口 | 右键菜单、快捷键、投放区、监视文件夹、`filee` 命令 |
| 内置 | ImageMagick、PDFium、PDFsharp、Skia、7-Zip、rhwp 等 |
| 另外下载 | FFmpeg 105 MB、Pandoc 44 MB、Ghostscript 20 MB、LibreOffice 等 423 MB、calibre 297 MB |

圆环的做法（`RadialController.cs`、`GestureDetector.cs`）：全局鼠标钩子看到「按着键拖过门槛」，就在光标处放一个不抢焦点的置顶透明窗口。资源管理器的拖放继续进行，窗口收到 `DragEnter` 才知道拖的是什么文件。放下时一律回报「复制」，所以原文件不会被移走。

## 三条路

| | A 接 Filee 的命令行 | **B 自己写常用格式（推荐）** | C 全部重写 |
| --- | --- | --- | --- |
| 格式 | 319 种 | 常用的约 20 种，够日常用 | 319 种 |
| 用户要装 | 要先装 Filee，或由插件下载 180 MB | 不用；影音第一次下载 FFmpeg | 不用 |
| 速度 | 每次约 1.2～1.9 秒，多半是启动 | 不用另启动 .NET，应该更快（未验证） | 同 B |
| 问题 | 装了 Filee 的人已经有圆环，插件没有意义 | 冷门格式没有 | 工作量不合理 |

A 可以留作 B 的补充：电脑上已装 Filee 时，冷门格式交给它。它的 `--json` 输出很好接。先不做。

### 实测 Filee 命令行

这台电脑，便携版，签名和 SHA-256 都核对过。每项只跑一次，数据目录另放。

| 操作 | 用时 |
| --- | --- |
| `version`（第二次） | 0.14 秒 |
| JPG → PNG／PDF／AVIF | 1.9／1.5／1.4 秒 |
| 3 张 PNG → WebP | 1.2 秒 |
| 30 张 JPG → WebP | 2.2 秒 |
| Markdown → DOCX／PDF | 1.2／3.4 秒 |
| PDF → PNG／DOCX | 各 1.5 秒 |

## 我们已有的

| 要做的 | 现成的 | 还缺 |
| --- | --- | --- |
| 读图片 | `preview-image`（系统解码器，加自己的 PNG、GIF、WebP） | HEIC、AVIF、RAW 要看系统有没有解码器 |
| 写 PNG、JPG | `tinyimg-core` | |
| 写 WebP | `tinyimg-core`，**只有无损** | 有损要靠 FFmpeg 或引入 libwebp |
| PDF → 图片 | `preview-pdf`（请 Windows 画） | 目前是为窗口写的，要加一个存成文件的入口 |
| 图片 → PDF，合并、拆分 | 编辑器用的 `lopdf` | 要新写 |
| Markdown → Word、网页、纯文本 | `documents`，从编辑器拆出来的 | |
| Word → PDF | 编辑器的 `word/print.rs` | 依赖 GPUI 的窗口，后台不能直接用 |
| 安全读取文件 | `safe-read` | |
| 知道资源管理器选了什么 | `explorer-trigger` | 目前只管按键，没有拖动 |
| 影片、声音 | 只有播放（`preview-media`） | FFmpeg |

JPG 转无损 WebP 通常会变大，所以在有损 WebP 解决前，不要给照片这一格。

## 圆环能不能做

能，Filee 已经证明这种做法在 Windows 上可行。我们自己写要先解决：

1. **不能拖慢鼠标。** Filee 用低级鼠标钩子，Windows 会等它处理完才移动光标，[有人因此卡住过](https://github.com/KnifeLemon/Filee/issues/511)。我们应改用 Raw Input（`explorer-trigger` 听键盘就是这样），它只收到一份副本。拖放期间能不能一直收到，**未验证**，是第一件要试的事。
2. **Ctrl 会冲突。** 在资源管理器里按 Ctrl 拖就是复制，Filee 后来为此加了开关。
3. **FinalTools 以管理员运行时无效。** Windows 不让普通权限的资源管理器把文件拖给管理员程序，这时要说明原因。
4. **常驻。** 要 `background: true`，闲置时独占内存不超过 10 MB。转换放在另一个进程，做完就结束。
5. **不能用积木画。** 圆环出现时 FinalTools 没有打开，只能由插件自己开窗口，和文件预览属于同一类例外。

2026-12-30 在真的资源管理器里试过：拖放期间 Raw Input 一直收得到，鼠标每次移动最慢 3.9 ms；圆环在拖过门槛后约 50 ms 出现；放在中间、按 Esc、放到格式上都对，原文件不动。有一次圆环没有显示，当时 Filee 也在运行，退出它之后 8 次都正常，原因没有证实。2026-12-31 又试了一次拖三个文件：各转成 PDF、合成一个 PDF、转成 PNG，和一好一坏时的失败提示，都对。

宿主不用改。以后想在 FinalTools 输入框带着文件时直接列出「转成 PNG」，就要改主程序：`plugin.json` 现在没有「我能处理哪些文件」这一栏。

## 建议做哪些格式

| 拖进来的 | 圆环上的 | 需要下载 |
| --- | --- | --- |
| 图片：JPG、PNG、WebP、BMP、TIFF、GIF、HEIC、AVIF、RAW | JPG、PNG、PDF；多张合并成一个 PDF | 不用 |
| PDF | PNG、JPG；多份合并、拆页 | 不用 |
| 影片：MP4、MOV、MKV、WebM、AVI 等 | MP4、GIF、WebM、MP3、M4A | FFmpeg |
| 声音：MP3、M4A、WAV、FLAC、OGG 等 | MP3、M4A、WAV、FLAC | FFmpeg |
| Markdown、Word、TXT | Word（从 Markdown）、网页、纯文本 | 不用 |

有 FFmpeg 之后再加有损 WebP、AVIF。压缩图片留给 TinyImg，压缩包、字体、CAD、3D、地图不做。

规则照 Filee 的：结果存在原文件旁边，不覆盖，重名加编号，失败就删掉写了一半的文件。

### 不承诺的

- **Word → PDF。** Filee 的[中文行距和页数问题](https://github.com/KnifeLemon/Filee/issues/280)还开着：用户的 33 页文档转出 47 页，用的还是 LibreOffice。作者正在另写排版引擎。
- **PDF → Word 保留排版。** [没有边框的表格](https://github.com/KnifeLemon/Filee/issues/138)目前会变成普通文字。

### FFmpeg

- 先找电脑上已有的，没有再问用户要不要下载。固定版本，核对 SHA-256，放在插件自己的文件夹，随插件一起移除。
- Filee 用的 9.1 完整版下载 105 MB、占 272 MB，许可证是 GPL-3.0。它是单独下载、单独运行的程序，不放进我们的包；界面和 README 要写明来源和许可证。
- 做的时候改用 essentials 版，只取里面的 `ffmpeg.exe`：下载约 37 MB，占 106 MB，要用的编码器都有。
- 不下载的替代做法是 Windows 自带的编码器：这台电脑有 H.264、AAC、MP3、FLAC、ALAC，但在 Windows 自带的编码器里没看到 WebM 用的 Opus，也不能做 GIF。效果未验证。

## 建议的顺序

1. **先试圆环。** 只做一个小程序：拖动时出现、收到文件、放下、取消，看会不会影响资源管理器和鼠标。不行就停下来重谈。
2. 转换库：图片和 PDF。
3. 插件：圆环加面板。面板用来拖入或粘贴文件、看进度、改设置。
4. 影片和声音，接 FFmpeg。
5. 从编辑器拆出导出，做 Markdown、Word、TXT。（2026-12-31 已做：`crates/documents`，编辑器和转换库共用。）

第 2、3 步做完就可以上架第一版。

## 要决定的

| # | 问题 | 建议 |
| --- | --- | --- |
| 1 | 走哪条路 | B：自己写常用格式 |
| 2 | 圆环自己开窗口、常驻后台 | 同意；没有圆环，就只是另一个 TinyImg |
| 3 | 按哪个键 | 按住 Ctrl 再开始拖才出现；拖到一半才按 Ctrl，仍是资源管理器的复制 |
| 4 | 影音用 FFmpeg，第一次用到时下载约 105 MB | 同意 |

名称和图标等圆环试成了再定。不用 Filee 的名字和图标，README 与 `NOTICE` 写明参考了它。
