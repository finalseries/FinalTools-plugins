# 分镜速写板

用数位笔画分镜的 FinalTools 插件，有自己的窗口。在 FinalTools 里打「分镜」打开。

**开发中。** 现在做完的是第一步「画」，还没有在真的数位板上试过，所以不发布（`UNRELEASED`）。整个计划在 [docs/storyboard-research.md](../../docs/storyboard-research.md)。

## 能做什么

- **四种版面**：日式直式（每页 5 格）、横式多格（6 格）、缩图（15 格）、首尾帧（2 对）。同一份镜头换个排法，画的东西不会变。画面比例有 16:9、9:16、2.39:1、4:3、1:1。
- **两层**：草稿层和线稿层分开画、分开擦，也可以各自隐藏。
- **标记**：运镜箭头、主体箭头、画框，以及每个镜头的景别和运镜。
- **参考图**：粘贴或拖进格子，垫在线稿下面，可以调深浅。
- **自动保存**：存在「文档 › 分镜速写板」，一个分镜一个 `.ftboard` 文件。画了两秒后就会存，关窗口时也会存。删掉插件，分镜还在。文件被别的程序改过时，不会盖掉它，会另存一份。
- **复制和存图**：复制出来的和屏幕上显示的一样，隐藏的层不会出现。

## 快捷键

| 按键 | 做什么 |
| --- | --- |
| `Ctrl+C` / `Ctrl+Shift+C` | 把整页 / 当前格复制成图片 |
| `Ctrl+V` | 把剪贴板里的图片垫在当前格下面 |
| `Ctrl+S` | 把这一页存成 PNG（分镜文件会自动保存，不用按） |
| `Ctrl+Z` / `Ctrl+Y` | 撤销 / 重做 |
| `B` `E` `A` `S` `R` | 笔、橡皮、运镜箭头、主体箭头、画框 |
| `1` / `2` | 草稿层 / 线稿层 |
| `F` / `0` | 放大当前格 / 回到整页 |
| `Tab` / `Shift+Tab` | 下一格 / 上一格 |
| `PageDown` / `PageUp` | 下一页 / 上一页 |
| 按住 `Alt` | 画直线 |
| 滚轮，按住空格或鼠标中键拖动 | 缩放，移动 |
| `Ctrl+N` / `Ctrl+O` / `Ctrl+Shift+S` | 新建、打开、另存分镜 |

## 数位笔

笔的压力走 Windows Ink。笔尾的橡皮可以直接擦。

画出来的线没有粗细变化时，多半是数位板的驱动没有打开 Windows Ink：在 Wacom 的设置里选笔，到「映射」页勾上「使用 Windows Ink」。插件发现装了数位板驱动、收到的却是鼠标时，会在窗口底部提醒。旧的板子不要为此更新驱动，例如 PTH-650 从 6.4.0 版起就不支持了，最后能用的是 6.3.46-2。

## 它不做的事

- 不联网，也不附带数位板的驱动。
- 现在还没有：秒数、内容、台词，画完以后再移动标记，镜头换顺序，播放，PDF。日式直式的那几栏先空着。
- 撤销最多 200 步，不包括换版面和比例。

## 为什么有自己的窗口

面板没有能画的地方，也收不到笔的压力，所以用 [GPUI](https://gpui.rs) 画自己的窗口（`"panel": false`）。关掉窗口，进程就结束。

## 开发

```sh
cargo test -p storyboard --lib               # 逻辑测试，包括不上屏幕的窗口
cargo test -p storyboard --test host         # 用 FinalTools 自己的宿主跑发行版程序，会开一个窗口几秒
FT_PEN=1 cargo test -p storyboard --test host a_pen    # 用 Windows 造的笔画，会占用指针；CI 上一直都跑
cargo run -p storyboard -- --data <文件夹> [--dark]     # 不经过 FinalTools 打开
FT_SHEETS=<文件夹> cargo test -p storyboard --lib sheets_to_look_at -- --ignored    # 把四种版面存成图片来看
```

`--data` 文件夹里的 `settings.json` 写上 `"folder"`，分镜就存到那里，不碰「文档」。

- `src/board.rs` 是镜头、画面和撤销；`src/sheet.rs` 决定一页上每样东西的位置，屏幕和导出都照它画。
- `src/ink.rs` 把笔画变成像素；`src/marks.rs` 是箭头和画框的形状；`src/export.rs` 把一页或一格做成图片。
- `src/file.rs` 读写 `.ftboard`：一个 zip，里面是 `board.json` 和参考图。
- `src/desk.rs` 和 `src/desk/` 是窗口：`canvas.rs` 是画面，`bars.rs` 是四周的工具。
- `unsafe` 代码都用于调用 Windows：`pen.rs` 收笔的压力，`clip.rs` 写剪贴板，还有 `file.rs` 换文件、`store.rs` 查文件夹和日期。

图标来自 [Lucide](https://lucide.dev)（ISC，见 `LICENSE-lucide`），运镜箭头是自己画的。
