# 格式转换

图片和 PDF 互转，视频和音频互转，Word、Markdown 和 TXT 互转，结果存在原文件旁边。不改原文件，不覆盖任何文件，不上传。只在第一次转视频、音频，或转成 WebP、AVIF，而电脑里没有 FFmpeg 时，问过你才联网下载。

## 怎么用

**圆环**：先按住 Ctrl，再拖文件。鼠标旁会出现圆环，拖到要的格式上放开就开始转。每个格式的方向是固定的：上 JPG，右 PNG，左 PDF（每个文件一份，或把 PDF 拆成单页），下合成一份 PDF；视频是上 MP4，右 GIF，下 MP3，左 WebM；音频是上 MP3，右 WAV，下 FLAC，左 M4A；Word 文件是上 Markdown，右网页，下 TXT；Markdown 是上 Word，右网页，下 TXT；TXT 是上 Word，右网页。放开后圆环缩小，显示进度和结果，转好后点它打开文件夹。拖出圆环时它留在原处，可以再拖回来；松开 Ctrl 才消失。放在中间、放到别处或按 Esc 就不转。拖到一半才按 Ctrl，还是文件资源管理器原来的复制。

**右键菜单**：选中文件，右键 ›「显示更多选项」›「FinalTools」（按住 Shift 再右键可以直接看到）。图片有调整尺寸、压缩、旋转、转换、清除拍摄信息；PDF 有合并、拆页、转图片；视频有转换和提取音频；音频和文档有转换。已经是那种格式的不列出来，一起选了几种文件时只列它们都能做的。选好后鼠标旁显示进度和结果，点它打开文件夹。

**面板**：在输入框打 `格式转换` 打开，把文件拖进去，再按要的格式。

圆环和右键菜单要插件在后台运行。以管理员身份运行的窗口里没有圆环，也没有这个右键菜单。可以在「管理中心 › 我的扩展」里关掉。

## 能转什么

| 从 | 到 |
| --- | --- |
| JPG、PNG、WebP、GIF、BMP、TIFF | JPG、PNG、PDF；右键菜单里还有 WebP、AVIF、HEIC、ICO、GIF、BMP、SVG |
| HEIC、AVIF、相机 RAW | 同上；要这台电脑的 Windows 装了对应的扩展，没装会说明 |
| PDF | 每页一张 JPG 或 PNG（200 dpi），或每页一个 PDF |
| 多个图片和 PDF | 按文件名的顺序（2 在 10 前面）合成一个 PDF |
| 视频：MP4、MOV、MKV、WebM、AVI 等 | MP4、WebM、GIF，或只留声音（MP3、M4A）；M4A 只在面板里 |
| 音频：MP3、M4A、WAV、FLAC、OGG 等 | MP3、WAV、FLAC、M4A |
| Word：DOCX、DOCM、DOTX | Markdown、网页、TXT |
| Markdown | Word、网页、TXT |
| TXT | Word、网页 |

- 照片会转正，保留颜色配置；转成 JPG 时保留拍摄时间、相机和位置。转成 PDF 时不带这些信息。
- 转成 WebP 和 AVIF 由 FFmpeg 来做，有损，WebP 质量 85。这两种和 ICO、GIF、BMP、SVG 都不带拍摄信息和颜色配置，颜色先换成 sRGB，广色域照片里最鲜艳的颜色会淡一点。
- 转成 HEIC 要 Windows 装了「HEIF 图像扩展」和「HEVC 视频扩展」，没装会说明；透明的地方变成白色。
- ICO 里有 256、128、64、48、32、16 像素几种，比原图大的不做；不是正方形的，两边留空。GIF 最多 256 色，半透明变成全透明或不透明。BMP 里透明的地方是白色。
- SVG 是把整张图片放进 SVG 文件，不是描成线条，放大后一样会糊。
- 透明的 AVIF 转成别的格式时，透明会丢掉：Windows 的解码器不给出透明，颜色也会差一点。
- 压缩用和 TinyImg 相同的做法：JPG 质量 80，PNG 最多 256 色，WebP 无损；「不超过 N MB」先降质量，不够再缩小尺寸。再压也不会变小的，不另存。最多 6000 万像素，动图不压。
- 缩小和旋转后，JPG 还是 JPG，PNG 还是 PNG；HEIC、WebP 等照片存成 JPG，有透明的存成 PNG。旋转 45° 时四角在 PNG 里透明，在 JPG 里是白色。
- 清除拍摄信息不重新压缩，画面一点不变：去掉时间、地点、相机、软件、作者和附带的小图，留下方向和颜色配置。动态照片里附带的影片也去掉。用于 JPG、PNG、WebP、HEIC 和 AVIF，会动的 HEIC 和 AVIF 除外。
- 这些结果的名字后面加上做了什么，例如 `照片-压缩.jpg`、`照片-50%.jpg`、`照片-90°.jpg`、`照片-无信息.jpg`。
- 透明的地方在 JPG 里变成白色。动图只取第一张。
- JPG 放进 PDF 时原样放入，不再压缩一次。
- 合并 PDF 时保留链接、批注、表单、图层和书签，每个文件一个书签。签名还看得见，但不再有效。
- 有多页的结果放在一个新文件夹里。
- 视频里的画面和声音已经是要的格式时原样放入，不再压缩，几秒就好。HDR 视频会转成普通亮度。
- GIF 最长 1 分钟，最宽 480 像素，每秒 15 张。更长的要先剪短。
- MP3、M4A 和 FLAC 保留歌名、歌手和封面。
- 文档转过去的是内容：标题、段落、粗体、斜体、删除线、列表、表格、链接、代码和图片。页眉页脚、分栏、颜色和字号不带过去。
- 网页是一个文件，图片在里面，不联网也能看。Markdown 里的图片放在旁边的「名字.files」文件夹里，移动时要一起带走。TXT 里图片只剩它的说明。
- Markdown 只带入这台电脑上的图片，网上的不去下载，留下说明文字。
- TXT 和 Markdown 可以是 UTF-8、UTF-16、GBK 或 Big5；转出来的是 UTF-8。
- 旧的 .doc 和有密码的 Word 文件转不了，要先在 Word 里另存成 .docx。Word 转 PDF 还没有。

## FFmpeg

视频、音频、WebP 和 AVIF 由 [FFmpeg](https://ffmpeg.org/) 来转。电脑里已有的（在 `PATH` 里，5.1 或更新，而且带有要用的编码器）直接用；没有就先问，同意后从 [gyan.dev 在 GitHub 的发布页](https://github.com/GyanD/codexffmpeg/releases/tag/9.1)下载 9.1 essentials 里的 `ffmpeg.exe`，约 37 MB，装好占 106 MB，只要一次。它的 SHA-256 写在插件里，每次用之前都核对，一样才会使用。它放在插件自己的文件夹的 `ffmpeg` 里，随插件一起移除。

FFmpeg 是另一个程序，插件只是运行它，插件包里没有它。这一份的许可是 GPL-3.0，许可文字和它放在一起，源代码在上面的发布页和 [FFmpeg 的网站](https://ffmpeg.org/download.html)。

## 做法

常驻的进程只管圆环、右键菜单和面板，不打开任何文件。每次转换另起一个进程，做完就退出。

- `crates/drag-ring`：圆环。只听鼠标（Raw Input），圆环留在原处等文件回来时也听 Esc 键，不用钩子，所以它再忙也不会拖慢鼠标。
- `crates/file-menu`、`crates/file-menu-shell`：右键菜单。Windows 要在资源管理器里加载一个 DLL，才能显示超过 16 项、或者选了超过 100 个文件的菜单，所以插件带了一个小的（`file_menu_shell.dll`）。它只显示菜单，再把选中的文件交给正在运行的插件；不打开文件，不启动程序，不联网。插件没在运行时没有菜单。它登记在当前用户的注册表里（`HKCU\Software\Classes`），插件退出时删掉；万一没删成，注销后也会自己消失。资源管理器用的是插件数据文件夹里的一份，所以不会挡住插件更新。
- `crates/convert-core`：转换。图片用 Windows 自己的解码器，GIF 和 WebP 除外；PDF 用 `lopdf` 读写，用 Windows 画；Word、Markdown 和 TXT 用 `crates/documents`，和文件编辑器是同一套；视频和音频用 FFmpeg，它只读得到要转的文件，不能联网，转换进程结束时跟着结束。

圆环的点子来自 [Filee](https://github.com/KnifeLemon/Filee)（MIT，KnifeLemon）。这里的程序是另写的，没有用它的代码。
