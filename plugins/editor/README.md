# 文件编辑器

轻巧的文件编辑器，有自己的窗口，能改四种文件：

| | 能做什么 |
| --- | --- |
| Word（`.docx`） | 样式、字体、字号、粗斜体、下划线、颜色、对齐、列表、缩进、行距、表格、图片、链接、分页符、查找替换 |
| PDF | 改页面上原有的字；高亮、加字、放图片、签名；旋转、删除、排序页面，插入另一个 PDF；选字、复制、查找 |
| Markdown | 直接在排版后的样子里改，随时切到源码 |
| 文本 | `.txt`、日志、配置等任何文本文件 |

在输入框打 `编辑`（或 `editor`、`word`、`pdf`、`markdown`、`txt`）打开。窗口里可以打开文件、新建，或从最近打开的里选；把文件拖进窗口也行。再选一次插件，会把已经开着的窗口叫到前面。

| 按键 | 作用 |
| --- | --- |
| `Ctrl+S`、`Ctrl+Shift+S` | 保存、另存 |
| `Ctrl+O`、`Ctrl+N`、`Ctrl+Shift+N` | 打开、新建同一种文件、新建文本 |
| `Ctrl+F`、`Ctrl+H` | 查找、替换；`Enter` 下一个，`Shift+Enter` 上一个 |
| `Ctrl+B`、`Ctrl+I`、`Ctrl+K` | 粗体、斜体、链接 |
| `Ctrl+滚轮`、`Ctrl+0` | 缩放、回到原来的大小 |
| Word：`Ctrl+U`，`Ctrl+L`、`E`、`R`、`J`，`Ctrl+[`、`Ctrl+]`，`Ctrl+Enter` | 下划线，左、中、右、两端对齐，字号减、加，分页符 |
| PDF：`V`、`H`、`T`、`E`，`Ctrl+\` | 选择、高亮、加字、改字，显示页面栏 |
| Markdown：`Ctrl+/`、`Ctrl+E`、`Ctrl+Enter` | 切到源码、行内代码、在代码块、表格、列表下面另起一段 |

Markdown 也可以照着写：行首的 `# `、`- `、`1. `、`[ ] `、`> `、三个反引号加空格，都会马上变成那种格式。贴上 Markdown 会照它的意思放进来。按住 `Ctrl` 单击链接，用浏览器打开。

## 导出

工具栏的「导出」把文件另外写成一种格式，先选种类，再选放在哪里。打开着的文件不变，还没保存的修改也会写进去。

| 打开的是 | 可以导出成 |
| --- | --- |
| Word | PDF、Markdown、网页、纯文本 |
| Markdown | Word、PDF、网页、纯文本 |
| 文本 | Word、PDF、网页 |
| PDF | Word（仅文字）、纯文本 |

- PDF 按 Word 里的纸张和页边距分页，标题不会单独留在页尾，字体放在文件里，链接可以点。页眉、页脚、页码和批注不会写进去。没有字体写得出的字用方框代替，并且会告诉你。
- 网页是一个文件，图片都在里面，不连网。Markdown 里的 HTML 只显示源码，不会执行。
- 从 Word 导出 Markdown 时，图片放在旁边的「文件名.files」文件夹。颜色、字号、合并的单元格这类 Markdown 没有的格式不会带过去。
- 从 PDF 导出只有文字，段落是照行的位置猜的；扫描件没有文字，导不出来。
- 要盖掉的旧文件会先留在备份文件夹里。

## 规则

- **没改过的内容原样保留。** Markdown 没动过的段落、列表项、表格行，一个字节都不变。Word 没动过的段落和部件原样写回，编辑器不会显示的东西（批注、图表、公式等）也带着。PDF 尽量只在文件后面加上改过的部分；删掉或改掉了内容时整份重写，旧的内容不会留在文件里。
- **写之前先核对。** 要写进文件的内容会先重新读一遍，和屏幕上的一致才写。
- **PDF 的字改不了时直说。** 扫描件、竖排的字、图形里的字改不了，改得太长会被版面截掉的也不写。这时可以选「盖住再写」：看上去改好了，但原来的字还在文件里，能被搜到。
- **看不懂的写法照原样显示。** Markdown 里的 HTML、公式、脚注、文件开头的 YAML 显示成源码，可以改，不会丢。
- **编码不变。** UTF-8、UTF-16、GBK、Big5 读得出来，也用原来的编码写回去。新输入的字那种编码里没有时，会先问要不要改用 UTF-8。
- **别的程序也改了同一个文件时先问。** 这边没有改动就直接读新的；有改动，保存时才问要覆盖还是另存。
- **每个文件第一次保存前留一份旧的**，在开始页的「打开备份文件夹」里，留最近 50 份。
- **自动保存草稿。** 改动后会定期保存草稿，失败时窗口底部会提示。下次打开时可以在开始页恢复最后一次成功保存的草稿。断电或退出时还没写完的修改可能会丢失。

加密或有数字签名的 PDF、有数字签名的 Word 只能查看。超过 512 KB 的 Markdown 先用源码打开（仍可切到排版）。PDF 最大可打开 512 MiB，Word 最大 256 MiB，其他文件最大 64 MiB。

## 它不做的事

- 不联网：Markdown 里的网络图片只显示说明文字，不会去下载。
- 打不开旧的 `.doc`，也打不开要密码的 PDF。
- Word 显示成一张连续的长页，导出 PDF 才分页（每一节用它自己的纸张和页边距），也不显示页眉、页脚和批注。
- PDF 一次改一行，改长了不会自动换到下一行。希伯来文、阿拉伯文、印地文、泰米尔文这类要连写或从右往左排的字写不进去。别的程序写的标注，凡是带引线、边框、多种字体的，只能移动和删除，不能改字。有 XFA 表单的 PDF 不能和别的表单合到一起。这里的签名是一张图，不是数字签名。
- 没有拼写检查。

签名存在插件自己的数据文件夹里，最多五个，在签名菜单里可以删掉。

## 为什么有自己的窗口

写文档要大的版面、输入法、选取和滚动，面板的组件做不到，所以这个插件用 [GPUI](https://gpui.rs) 画自己的窗口（`"panel": false`）。不用 WebView，窗口全关掉后进程就结束。

## 开发

```sh
cargo test -p editor --lib                 # 逻辑测试，包括不上屏幕的窗口：打字、保存、草稿、改 PDF
cargo test -p editor --test host           # 用 FinalTools 自己的宿主跑发行版程序，会开一个窗口几秒
cargo run -p editor -- --data <文件夹> [--dark] [文件…]    # 不经过 FinalTools 打开，设置和草稿放在那个文件夹
FT_SEED=7 FT_ROUNDS=20000 cargo test -p editor --lib any_change   # 随机改 Markdown 再写回，换个种子跑久一点
FT_DOCX=<文件夹> cargo test -p editor --lib real_files            # 里面每份 .docx 改一处、写回、核对
FT_EXPORT=<文件夹> cargo test -p editor --lib export::tests::files_named -- --ignored    # 用真正的字体导出里面每个文件
FT_PDF=<文件夹> cargo test -p editor --lib real_files             # 里面每份 PDF 改字、写回、核对
```

- `src/md/` 读写 Markdown：`parse.rs` 用 pulldown-cmark 读成自己的结构并记住原文位置，`write.rs` 比对前后，只写不同的部分。`src/rich.rs` 是排版视图，建立在 [gpdoc](https://github.com/hhhjin/gpdoc) 上；`src/nodes.rs` 在两种结构之间转换；`src/code.rs` 给代码上色。
- `src/word/` 是 Word：`pack.rs` 和 `xml.rs` 读写压缩包和 XML，`model.rs` 是文档，`styles.rs` 算出每段的样子，`edit.rs` 和 `cut.rs` 改它，`layout.rs` 排版，`view.rs` 显示和输入。
- `src/pdf/` 是 PDF：`paper.rs` 管文件里的对象、撤销和写回（lopdf），`press.rs` 在别的线程画页面（hayro），`read.rs` 读出每个字的位置，`words.rs` 改页面原有的字，`notes.rs` 是批注，`pages.rs` 是页面，`fonts.rs` 把系统字体里用到的字放进文件，`view.rs` 和 `sheet.rs` 是显示和操作。
- `src/export/` 是导出：各种文件先变成 Markdown 那种结构（`blocks.rs`），再写成 `docx.rs`、`html.rs`、`plain.rs`。PDF 由 `src/word/print.rs` 把排好的 Word 切成页，`src/pdf/made.rs` 写成文件。
- `src/plain/` 是文本和源码的编辑器，只排版看得见的行，十万行也一样快。
- `src/text.rs` 管编码和换行，`src/file.rs` 管保存、冲突和备份，`src/store.rs` 管草稿、签名和最近文件。
- `src/desk.rs` 和 `src/desk/` 是一个窗口：工具栏、菜单、查找栏、签名板。`src/app.rs` 是程序和 FinalTools 之间的部分。插件运行时的 `unsafe` 代码都用于调用 Windows，位于 `app.rs`、`file.rs`、`text.rs` 和读取剪贴板序列号的 `word/view.rs`。宿主测试 `tests/host.rs` 也会调用 Windows。

图标来自 [Lucide](https://lucide.dev)（ISC，见 `LICENSE-lucide`）。
