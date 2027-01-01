# 图片和视频轻编辑（2027-01-01）

**所有者 2027-01-01 决定：独立做一个「图片与视频编辑」插件，单独一个入口。** 研究时的建议是补进主程序和文件工具，因为大半功能那里已经有了。现在改为入口独立，能共用的代码（读写图片、剪视频）放在 `convert-core`。

**进度：** 图片部分已经写好（[plugins/media-editor](../plugins/media-editor/)），还没发布。视频还没写。

## 已经有什么

| 想要的 | 现状 | 还缺 |
| --- | --- | --- |
| 箭头、矩形、椭圆、直线、画笔、文字、编号、马赛克、模糊、撤销、图层 | 主程序的截图已有（`ft-shot-core` 的 `annotate::Tool` 共 9 种） | 只能在截图当下标注。贴图和从文件、剪贴板打开的图片，菜单里没有标注 |
| 裁剪 | 截图时选区域 | 不能裁已有的图片。工具里也没有实色遮挡 |
| 缩放、旋转、压缩、清除拍摄信息、去纯色背景 | 格式转换的右键菜单已有，随 0.4.0 上架；去背景已合并未发布 | 面板（「大图」）还没做 |
| 视频剪一段 | 已选定的「大图」原型里有，排在文件工具的 PR 3 | 还没写 |
| 录屏、转成 GIF | 录屏已有，转 GIF 在 FinalTools #453，还没合并 | 录完不能剪。录屏规格把剪辑列为不做 |
| 多段拼接、字幕、转场 | 没有 | 先不做 |

## 怎么做

- **自己的窗口**，和文件编辑器、AI 生图一样（`panel: false`）。画布和时间线要地方，也要能拖文件进来。打开图片出现画布，打开视频出现时间线，不用先选模式。
- **标注在插件里自己写，样子照截图的。** 原本打算从主程序搬 `ft-shot-core` 的 `annotate`，动手时放弃了：它的位置只能是整数，线最粗 24 像素，在 6000 像素宽的照片上几乎看不见；没有实色遮挡；裁剪和旋转以后也退不回去。要补这些得先改主程序的截图。箭头的形状和马赛克的做法保持一样。
- **裁剪、旋转和尺寸不改底图。** 只记下留哪一块、转几次、多大，标注记在原图的位置上。所以裁完还能移动标注，撤销也不用另存整张图。
- **剪视频和文件工具共用一套。** 起止时间加进 `convert-core`。文件工具以后的「剪一段」用同一段代码。FFmpeg 不能跨插件拿，两个都装的人可能要各下载一次，除非电脑的 `PATH` 里已有。
- **结果另存新文件**，放在原文件旁边，不改原文件。

顺序：

1. 0.1.0 图片：打开、拖入、粘贴，裁剪、旋转、画笔、箭头、方框、文字、遮挡、尺寸，复制和导出。
2. 0.2.0 视频：播放，选一段，导出 MP4，可不要声音。
3. 以后：留下几段合成一个；从贴图和录屏完成的提示直接打开。

### 图片要注意的

- 标注和导出都用原图的像素。[预览解码](../crates/preview-image/src/plan.rs)会按内存预算缩小，不能拿来导出。
- 敏感内容默认用不透明的实色。马赛克和模糊只是视觉效果。复制和保存的结果不带原图、EXIF 或缩略图。
- 方向先按 EXIF 转正，由 [convert-core](../crates/convert-core/src/photo.rs) 读写。撤销记操作，不复制整图：6000 × 4000 的图一份约 92 MiB。

### 视频要注意的

- 画面可以放进 GPUI 的窗口：[音乐插件](../plugins/roon/src/stage.rs)已经用子窗口加 DirectComposition 这样做。放进 FinalTools 的面板则要主程序先加积木。
- FFmpeg 的[进程控制、进度](../crates/convert-core/src/media.rs)、[HDR 转普通亮度](../crates/convert-core/src/media.rs)和[不覆盖文件](../crates/convert-core/src/place.rs)都能沿用，要新加的是起止时间，以及按选段长度算的进度。
- **待验证：** 播放器用的也是 Media Foundation。如果它和下面的导出接口一样不看 MP4 编辑列表，画面上选的那一帧会和 FFmpeg 剪到的差 2～3 帧，需要换算。

## 用什么剪视频

**用 FFmpeg 重新编码。** Windows 的 [MediaComposition](https://learn.microsoft.com/en-us/windows/apps/develop/media-authoring-processing/media-compositions-and-editing) 不用下载，但遇到有 B 帧的视频会剪错位置。

### 实测

素材是 FFmpeg 9.1 生成的 12 秒视频：画面里写着帧的编号，每到整秒响一声。取 [3.5, 8.5) 秒，核对每一帧的编号，以及声音响起时画面到了哪里。Windows 的接口用 `Precise`、默认配置。素材不是真的手机录像。

| 素材 | Windows：画面 | Windows：声音相对画面 | FFmpeg |
| --- | --- | ---: | --- |
| 1080p30 H.264，没有 B 帧（720p、3 秒） | 一帧不差 | +21 毫秒 | 没测 |
| 1080p30 H.264，有 B 帧 | 提前 2 帧 | −45 毫秒 | 一帧不差，0 毫秒 |
| 同上，带 90° 旋转标记 | 提前 2 帧，方向正确 | −45 毫秒 | 没测 |
| 1080p HEVC 10 位 HLG | 提前 3 帧，底边多 8 行黑边（1088 行） | −79 毫秒 | 没测 |
| 4K60 HEVC | 提前 3 帧，底边多 16 行（2176 行） | −29 毫秒 | 一帧不差，0 毫秒 |
| 可变帧率 H.264 | 首尾画面正确，没有逐帧核对时间 | −12 毫秒 | 没测 |

- **提前的那几帧在选区外。** 剪掉的画面会出现在开头，结尾则少几帧。
- **原因是 Windows 不看 MP4 的编辑列表。** 只去掉 B 帧，画面就一帧不差，剩下的 21 毫秒正好是 AAC 开头的一段空白（1024 个采样）。
- 改用 `MediaTranscoder` 一样提前 2 帧。
- 传入原片的配置（`CreateFromFileAsync`）时，带旋转标记的竖拍视频会变成横的，两边是黑边。默认配置没有这个问题。
- 测试程序有 3 次在显示完成后没有按时退出，到 25 秒被强制结束。原因没查。
- **没有速度结论。** 测试时别的编译占满了处理器，同样的导出从 5 秒到 17 秒都有。

### 不重新编码的剪辑

第一版报告测过：从 5.5 秒起直接复制，文件里仍留着起点前的 **45 帧**，播放时看不到，但取得出来。[FFmpeg 的说明](https://ffmpeg.org/ffmpeg.html#Main-options)也写了会保留这一段。所以默认重新编码。以后若提供「快速」，要说明会带出选区外的内容。[Flect](https://github.com/Ko7ayuki/Flect) 也提供按关键帧复制的选项。

### 动手前还要验证

1. 真的手机录像：竖拍、HDR、可变帧率，看画面、方向、颜色和音画同步。
2. 播放器停住的那一帧和导出的第一帧是否相同。
3. 电脑空闲时的导出速度，以及 10 分钟以上的视频和中途取消。

## 七款图片与视频编辑器的交互参考

只借鉴交互，用现有的 Rust 程序实现。嵌入前端项目还需管理 WebView、脚本资源和文件交接。本地处理图片也可能附带网络请求，例如 [Squoosh 的隐私说明](https://github.com/GoogleChromeLabs/squoosh#privacy)列出了统计数据。

| 项目与说明 | 技术栈与仓库许可 | 轻量编辑最值得借鉴的交互 | 默认行为与易误解之处 |
| --- | --- | --- | --- |
| [Filerobot Image Editor](https://github.com/scaleflex/filerobot-image-editor/blob/master/README.md) | React、Konva，提供原生 JS 封装。[MIT](https://github.com/scaleflex/filerobot-image-editor/blob/master/LICENSE) | 从「裁剪」或「标注」入口直接打开对应工具，按需显示选项，可随时对照原图。 | [默认工具是裁剪，保存质量为 0.92](https://github.com/scaleflex/filerobot-image-editor/blob/master/packages/react-filerobot-image-editor/src/context/defaultConfig.js#L94-L103)。导出 JPEG 仍有损。 |
| [TOAST UI Image Editor](https://github.com/nhn/tui.image-editor/blob/master/README.md) | JavaScript、Fabric.js、Canvas。[MIT](https://github.com/nhn/tui.image-editor/blob/master/LICENSE) | 文字和形状可单独选中、移动、删除，误操作可用快捷键撤销。 | [`toDataURL()` 默认输出 PNG](https://github.com/nhn/tui.image-editor/blob/master/apps/image-editor/src/js/imageEditor.js#L1500-L1519)，保留画面像素，重新打开后无法逐个编辑标注。 |
| [JS Paint](https://github.com/1j01/jspaint/blob/master/README.md) | JavaScript、Canvas 2D。[MIT](https://github.com/1j01/jspaint/blob/master/LICENSE.txt) | 撤销后另画一笔仍能找回原分支。保存 JPEG 后也能撤销画质变化，再另存 PNG。 | [新画布默认 PNG](https://github.com/1j01/jspaint/blob/master/src/functions.js#L648)，[打开文件时记录原格式](https://github.com/1j01/jspaint/blob/master/src/functions.js#L1050)。[撤销只恢复画布](https://github.com/1j01/jspaint/blob/master/README.md#supported-file-formats)，已写入磁盘的 JPEG 仍有损。 |
| [Squoosh](https://github.com/GoogleChromeLabs/squoosh/blob/dev/README.md) | TypeScript、Preact、WebAssembly 编解码器。[Apache-2.0](https://github.com/GoogleChromeLabs/squoosh/blob/dev/LICENSE) | 拖动分隔线看同一位置的细节，[两侧同步缩放](https://github.com/GoogleChromeLabs/squoosh/blob/dev/src/client/lazy-app/Compress/Output/index.tsx#L211-L222)，同时显示[体积变化](https://github.com/GoogleChromeLabs/squoosh/blob/dev/src/client/lazy-app/Compress/Results/index.tsx#L65-L116)。 | 初始对比用 [MozJPEG](https://github.com/GoogleChromeLabs/squoosh/blob/dev/src/client/lazy-app/Compress/index.tsx#L299-L315)，[默认质量 75](https://github.com/GoogleChromeLabs/squoosh/blob/dev/src/features/encoders/mozJPEG/shared/meta.ts#L19-L24)，属于有损压缩。 |
| [VidCutter](https://github.com/ozmartian/vidcutter/blob/master/README.md) | Python、PyQt5、libmpv、FFmpeg。[GPL-3.0](https://github.com/ozmartian/vidcutter/blob/master/LICENSE)（[源码允许后续版本](https://github.com/ozmartian/vidcutter/blob/master/vidcutter/libs/videoservice.py#L10-L13)） | 标记起止点，把保留片段加入[可重排列表](https://github.com/ozmartian/vidcutter/blob/master/vidcutter/videocutter.py#L141-L147)，按顺序拼接。 | [SmartCut 默认关闭](https://github.com/ozmartian/vidcutter/blob/master/vidcutter/videocutter.py#L115)。普通剪切直接复制码流，起点可能偏移。开启后可[重编码切点附近的视频，复制中段](https://github.com/ozmartian/vidcutter/blob/master/vidcutter/libs/videoservice.py#L295-L386)。 |
| [Omniclip](https://github.com/omni-media/omniclip/blob/main/README.md) | TypeScript、@benev/slate、WebCodecs、[FFmpeg.wasm](https://github.com/omni-media/omniclip/blob/main/s/context/controllers/video-export/helpers/FFmpegHelper/helper.ts#L24-L40)。根目录 [MIT](https://github.com/omni-media/omniclip/blob/main/LICENSE)，[包清单标 ISC](https://github.com/omni-media/omniclip/blob/main/package.json#L24)，复用前需核对。 | 在时间线上拖动片段两端修剪、拆分，在预览画面直接调整文字和尺寸。 | 本地处理也会转码。导出时用 [WebCodecs 逐帧编码 H.264](https://github.com/omni-media/omniclip/blob/main/s/context/controllers/video-export/parts/encode_worker.ts#L22-L60)，有损。 |
| [mpv-webm](https://github.com/ekisu/mpv-webm/blob/master/README.md) | MoonScript 编译为 Lua 脚本，调用 mpv 编码。[MIT](https://github.com/ekisu/mpv-webm/blob/master/LICENSE) | 播放中按 `Shift+W` 唤出菜单，[用 `1`、`2` 定起止点，`p` 预览，`e` 导出](https://github.com/ekisu/mpv-webm/blob/master/src/MainPage.moon#L1-L11)。 | [默认编码为 WebM/VP8，目标大小 2,500 KB](https://github.com/ekisu/mpv-webm/blob/master/src/options.lua#L40-L73)，有损。静音和字幕显示状态也会影响成片。 |
