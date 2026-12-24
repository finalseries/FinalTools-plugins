# 文件编辑器

轻巧的文件编辑器，有自己的窗口。Markdown 直接在排版后的样子里改，不用看着源码想象结果；也能改 `.txt`、日志、配置等任何文本文件。

在输入框打 `编辑`（或 `editor`、`markdown`、`md`、`txt`）打开。窗口里可以打开文件、新建，或从最近打开的里选；把文件拖进窗口也行。再选一次插件，会把已经开着的窗口叫到前面。

| 按键 | 作用 |
| --- | --- |
| `Ctrl+S`、`Ctrl+Shift+S` | 保存、另存 |
| `Ctrl+O`、`Ctrl+N`、`Ctrl+Shift+N` | 打开、新建 Markdown、新建文本 |
| `Ctrl+F` | 查找，`Enter` 下一个，`Shift+Enter` 上一个 |
| `Ctrl+/` | Markdown 在排版和源码之间切换 |
| `Ctrl+B`、`Ctrl+I`、`Ctrl+E`、`Ctrl+K` | 粗体、斜体、行内代码、链接 |
| `Ctrl+Enter` | 在代码块、表格、列表下面另起一段 |
| `Ctrl+滚轮`、`Ctrl+0` | 缩放、回到 100% |

也可以照着写：行首的 `# `、`- `、`1. `、`[ ] `、`> `、三个反引号加空格，都会马上变成那种格式。贴上 Markdown 会照它的意思放进来。按住 `Ctrl` 单击链接，用浏览器打开。

## 规则

- **只写改过的地方。** 没动过的段落、列表项、表格行，一个字节都不变：`*` 还是 `*`，缩进、空行、换行方式也一样。改过的地方跟着这份文件原来的习惯写。
- **写之前先读一遍。** 要写进文件的内容会先重新解析，和屏幕上的一致才写。Markdown 说不出来的样子不会硬写，会告诉你是哪一段。
- **看不懂的写法照原样显示。** HTML、公式、脚注、文件开头的 YAML 显示成源码，可以改，不会丢。
- **编码不变。** UTF-8、UTF-16、GBK、Big5 读得出来，也用原来的编码写回去。新输入的字那种编码里没有时，会先问要不要改用 UTF-8。
- **别的程序也改了同一个文件时先问。** 这边没有改动就直接读新的；有改动，保存时才问要覆盖还是另存。
- **每个文件第一次保存前留一份旧的**，在开始页的「打开备份文件夹」里，留最近 50 份。
- **没保存的修改不会丢。** 改动后几秒内就存成草稿；FinalTools 结束或电脑断电，下次打开时能在开始页恢复。

超过 512 KB 的 Markdown 先用源码打开（仍可切到排版），64 MiB 以上的文件不打开。

## 它不做的事

不联网：Markdown 里的网络图片只显示说明文字，不会去下载；只显示这台电脑上的图片。没有拼写检查，也不能导出成别的格式。

## 为什么有自己的窗口

写文档要大的版面、输入法、选取和滚动，面板的组件做不到，所以这个插件用 [GPUI](https://gpui.rs) 画自己的窗口（`"panel": false`）。不用 WebView，窗口全关掉后进程就结束。

## 开发

```sh
cargo test -p editor --lib                 # 逻辑测试，包括不上屏幕的窗口：打字、保存、草稿、切换
cargo test -p editor --test host           # 用 FinalTools 自己的宿主跑发行版程序，会开一个窗口几秒
cargo run -p editor -- --data <文件夹> [--dark] [文件…]    # 不经过 FinalTools 打开，设置和草稿放在那个文件夹
FT_SEED=7 FT_ROUNDS=20000 cargo test -p editor --lib any_change   # 随机改 Markdown 再写回，换个种子跑久一点
```

- `src/md/` 读写 Markdown：`parse.rs` 用 pulldown-cmark 读成自己的结构并记住原文位置，`write.rs` 比对前后，只写不同的部分。
- `src/rich.rs` 是排版视图，建立在 [gpdoc](https://github.com/hhhjin/gpdoc) 上；`src/nodes.rs` 在两种结构之间转换；`src/code.rs` 给代码上色。
- `src/plain/` 是文本和源码的编辑器，只排版看得见的行，十万行也一样快。
- `src/text.rs` 管编码和换行，`src/file.rs` 管保存、冲突和备份，`src/store.rs` 管草稿和最近文件。
- `src/desk.rs` 是一个窗口，`src/app.rs` 是程序和 FinalTools 之间的部分。`unsafe` 代码只在 `app.rs`、`file.rs` 和 `text.rs`，都是调用 Windows。
