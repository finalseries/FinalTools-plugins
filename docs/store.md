# 商店格式与发布步骤

FinalTools 的安装器（FinalTools 仓库的 `ft-plugin-store`）定下的索引与包格式，本仓库的 `ft-store` 工具照它产出。改格式先改安装器，再改这里。

## 插件包（zip）

- 文件名 `<id>-<version>.zip`，附在 tag 为 `<id>-v<version>` 的 Release 上。
- 条目只在 zip 根目录：没有文件夹条目，名称里没有 `/` 或 `\`。名称 1 到 128 字节的 ASCII 字母、数字、`.`、`_`、`-`，不以 `.` 开头；不分大小写不重复。
- 必含 `plugin.json`，以及它的 `entry` 所指的 `.exe`（64 位 Windows 的程序，不是 DLL，C 运行库已链接进去，文件说明就是 `plugin.json` 的 `name`，英文名另有一份，由 Windows 按自己的语言选）；`plugin.json` 写了 `icon` 就必含那个 `.png`（至多 1 MiB）。可以带 `LICENSE`、`README.md` 等；有右键菜单的插件（用 `file-menu`）还带 `file_menu_shell.dll`，由 `tools/pack.sh` 一起编出来。
- 压缩方法只有 stored（0）和 deflate（8）；不加密、不用 zip64、不分卷。CRC-32 会被验证；解压后的大小必须等于中央目录宣告的大小。
- 上限：32 个条目，单个条目解压后 64 MiB，总共 96 MiB，解压比超过 100 倍拒收；整个包 1 字节到 64 MiB。

## index.json

UTF-8，至多 1 MiB，至多 500 个插件，发布在固定 tag `store-index` 的 Release 上：

```
https://github.com/finalseries/FinalTools-plugins/releases/download/store-index/index.json
https://github.com/finalseries/FinalTools-plugins/releases/download/store-index/index.json.sig
```

不用 `releases/latest`：每个插件各自发 Release 时 latest 会变。每次更新索引就替换这个 Release 的两个资产。

```json
{
  "v": 1,
  "generated": 1797612741,
  "plugins": [
    {
      "id": "tinyimg",
      "name": "TinyImg",
      "version": "0.2.0",
      "author": "FinalTools",
      "description": "……",
      "api": 2,
      "keywords": ["tinyimg", "压缩图片"],
      "icon": "https://github.com/finalseries/FinalTools-plugins/releases/download/tinyimg-v0.2.0/icon.png",
      "en": { "name": "TinyImg", "description": "…" },
      "package": {
        "url": "https://github.com/finalseries/FinalTools-plugins/releases/download/tinyimg-v0.2.0/tinyimg-0.2.0.zip",
        "size": 863117,
        "sha256": "02c03cd5…"
      },
      "page": {
        "summary": "把 PNG、JPG、WebP 压小，画面几乎不变",
        "features": ["……"],
        "changes": ["……"],
        "released": "2026-12-24",
        "needs": "……", "network": "……", "running": "……", "cost": "……", "note": "……",
        "icon": { "url": "……/tinyimg-v0.2.0/icon.png", "size": 36061, "sha256": "628636b8…" },
        "shots": [
          { "title": "拖进来就压好", "url": "……/store-index/tinyimg-done-66af1ffd5873.png", "size": 499115, "sha256": "66af1ffd…" }
        ],
        "en": { "summary": "…", "features": ["…"], "changes": ["…"], "shots": [{ "title": "…", "url": "……", "size": 499115, "sha256": "66af1ffd…" }] }
      }
    }
  ]
}
```

- `generated` 是 Unix 秒整数。
- `id`、`name`、`version`、`author`、`description`（可省）、`keywords`、`panel`（省略即 `true`）、`background`（省略即 `false`）、`en`（英文的 `name`、`description` 和 `removal`）的规则同 `plugin.json`（`ft_plugin_core::manifest`），而且**必须和包内 `plugin.json` 逐字相等**，否则 FinalTools 拒装。`api` 是该 `plugin.json` 的 `api`。`id` 不可重复。未知字段忽略。
- `package.url` 与 `icon` 必须是 `https://github.com/finalseries/FinalTools-plugins/releases/download/<tag>/<file>`，恰好两段，每段 1 到 128 字节的 ASCII 字母、数字、`.`、`_`、`-`，不以 `.` 开头，没有查询串或片段。`size` 1 字节到 64 MiB；`sha256` 是 zip 的 SHA-256，64 位小写十六进制。

- 最外层还可以有 `news`（FinalTools 自己的新功能，至多 5 项）和 `collections`（专题，至多 4 项），见下面的「首页的大图和专题」。
- `page` 是商店页面上要显示的内容，可省，规则见 `vendor/ft-plugin-store/page.rs`，其中 `news` 的规则在同目录的 `news.rs`。它不影响装什么、跑什么：不合规则时 FinalTools 只略过这一段，插件照样列出；FinalTools 0.8.1 和更早的版本不认识它，会忽略。图标至多 1 MiB，截图至多 2 MiB，大小和 SHA-256 不符就不显示。
- 两处 `en` 是同样的内容的英文，FinalTools 的界面不是中文时显示它。不认识它的旧版会忽略，照旧显示中文。

## 商店页面的内容

每个插件的 `store/store.json` 是它在商店里的一句话介绍、功能、更新内容和截图，`ft-store index` 照它填 `page`：

| 栏位 | |
| --- | --- |
| `version` | 这份内容写的是哪一版。必须等于 `plugin.json` 的版本，否则做不出索引：发新版时要一起改 `changes` 和 `released` |
| `released` | 日期，`2026-12-24` 这样写 |
| `summary` | 列表里的一句话，至多 40 字 |
| `category` | 分类：`files` 文件、`ask` AI 与查询、`media` 影音与创作、`system` 设备与系统。没有写的只出现在「全部」 |
| `online` | 联不联网，照代码写：`true` 会联网，局域网也算；`false` 完全不联网。拿不准就不写 |
| `features`、`changes` | 能做什么、这一版改了什么。各至多 8 条，每条至多 100 字 |
| `news` | 商店首页的大图，见下一节。可省 |
| `needs`、`network`、`running`、`cost`、`note` | 需要什么、会连到哪里、关掉面板之后、费用、其他要说的。可省，每条至多 100 字 |
| `shots` | 至多 5 张，`{ "file", "title" }`：`store/` 里完整的 PNG（至多 2 MiB，每边至多 4096 像素）和至多 24 字的标题 |
| `en` | `summary`、`features`、`changes`、`needs`、`network`、`running`、`cost`、`note`、`shots` 的英文（`news` 的英文写在它自己的 `en` 里），每个插件都要有。中文有几条，英文就有几条。`summary` 至多 80 个字符，标题至多 48 个，其余每条至多 200 个。`shots` 放英文界面的截图；还没有时写同一个文件，配英文标题 |

`plugin.json` 的 `en` 是英文的 `name`、`description` 和（中文有时才有的）`removal`。怎么写英文见 [`languages.md`](languages.md)。

截图放在 Release `store-index` 上，文件名带内容的 SHA-256 前 12 位，所以换了图就是另一个文件，旧索引指的那张不会变。

### 首页的大图和专题

格式和字数见 [`.agents/skills/store-news/FORMAT.md`](../.agents/skills/store-news/FORMAT.md)，怎么写见同目录的 `SKILL.md`。规则只有一份，就是 FinalTools 自己的 `news.rs`：FinalTools 读列表时，不合规则的那一项不声不响地略过，所以 `ft-store` 有一处不对就停下，写明是哪个文件的哪一栏。

- 插件的大图是它的 `store.json` 里的 `news`，图片放在同一个 `store/` 文件夹。
- FinalTools 自己的新功能和专题写在 `store/front.json` 的 `news` 和 `collections`，图片放在它旁边。

两处的图片都用文件名写：`news` 的 `cover.file` 和 `sections[].shot`。`ft-store index` 把它们换成 `url`、`size`、`sha256`（段落里的叫 `image`），和截图一起放到 Release `store-index`。

不用打包就能检查，在仓库根目录：

```sh
cargo run -q -p ft-store -- check            # 所有插件和 store/front.json
cargo run -q -p ft-store -- check roon       # 只看这几个插件
```

### 拍截图

只检查面板内容时，可以先运行下面的命令，把 `currency` 换成相应的插件 ID。它会校验界面树，列出本次生成的 JSON 路径，配图也在 `target/shot-panels` 下。无需 FinalTools 仓库，也不会打开窗口或改动已有截图。要检查排版、颜色或准备上架时，仍需拍图。

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tools\shots.ps1 -PanelsOnly -Only currency
```

截图是真的面板加虚构的内容，不会拍到任何人的文件、应用或音乐：每个插件的 `store_shots` 测试把面板带到要拍的样子，FinalTools 的窗口照画出来。

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tools\shots.ps1 -FinalTools <FinalTools 的 checkout> [-Only <id>] [-Look dark] [-Language en]
```

每张会在屏幕左上方出现两三秒，不抢焦点；这时不要让别的窗口盖住它。结果在 `target/shots`，看过之后把要用的复制成 `plugins/<id>/store/<名字>.png`。英文界面的用 `-Language en` 拍，结果在 `target/shots/en`，复制成 `<名字>-en.png`，写进 `store.json` 的 `en.shots`。用到的封面和应用图标由 `tools/shots/samples.py` 画出；`made-*.jpg` 是为本仓库用生图模型做的。

用自己的窗口放进面板的插件（汇率、Home Assistant、LocalSend），`shots.ps1` 只拍得到外框。面板里的画面由各自 `window` 下的 `look.rs` 用显卡画出，不会上屏幕，运行方法写在文件里；画出的 PNG 是预乘透明度的，叠到外框输入栏下面就是商店的图。汇率和 Home Assistant 的由 `tools/shots/hosted.py` 叠好，中文或英文都行，也不会上屏幕，用法写在文件开头。

复古游戏的图要有游戏在跑：`tools/shots/retro.py` 摆好可以展示的自制游戏和画出来的封面，插件自己的测试画出面板，再由它放进窗口里，用法写在文件里。

系统监控有自己的窗口：它的测试 `store` 用虚构的电脑、进程、连接和历史打开每一页，再由 `tools/shots/window.py` 拍下来，用法写在 `plugins/system-monitor/tests/store.rs` 开头。

格式转换和快捷圆环的圆环不在面板里：`drag-ring` 的例子 `looks` 用程序自己的画法把它写成图，`tools/shots/ring.py` 再把它放到虚构的文件窗口或空白的底色上，用法写在文件里。

分镜速写板也有自己的窗口：`tools/shots/storyboard.py` 在别人看不到的桌面上打开它自带的示例，一次拍完商店的五张，中文或英文都行，用法写在文件开头。

文件编辑器的窗口由 `tools/shots/editor.py` 同样在别人看不到的桌面上拍：它先写出虚构的 Word、PDF 和 Markdown，再打开它们，用法写在文件开头。

图片与视频编辑同样在别人看不到的桌面上拍：`tools/shots/media_editor.py` 画出虚构的订单，打开样图，再照步骤点好，中文或英文都行，用法写在文件开头。

文件预览的图由 `tools/shots/preview.py` 拍，最后一个参数选 `zh` 或 `en`，用法写在文件开头。

## index.json.sig

base64（标准字母表、补等号）的 64 字节 `r‖s` ECDSA P-256 签名，签的是 `SHA-256(index.json 发布的原始字节)`，不做任何正规化；可带一个结尾换行，至多 1 KiB。密钥与 `FinalTools-update.json` 的同一把，由 `tools/publish.ps1` 签；`ft-store` 不碰密钥。

## 发布

插件以用户的身份运行，什么都能做，所以用户装到的程序必须就是审核过的那份源码编出来的：

1. PR 合并后，CI 在 GitHub 托管的 `windows-latest` 上，从合并后的提交重新编译并打包每个插件（`tools/pack.sh`，`--locked`，不用缓存）。`main` 上只留最新那次提交的 CI：又有 PR 合并时，还没跑完的旧一轮会自动取消，新的一轮已包含它的改动。发布时不用等这一轮，也不用叫大家停止合并：用下面的「发布用自己的一轮」。
2. GitHub 为每个包的 SHA-256 与提交签一份来源证明（artifact attestation），包留在那次运行的 `packages` 里。
3. 所有者（或所有者授权的代理）执行 `tools/publish.ps1`。它只收有这份证明的包：由本仓库的 `ci.yml` 在 GitHub 的机器上从 `main` 的那个提交编出来，一个字节都没变。

开发者机器上编的包不发布。还不能给人用的插件，在它的文件夹里放一个 `UNRELEASED` 文件：`tools/pack.sh` 跳过它，所以没有包，也不会发布；CI 照样检查和测试它。

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tools\publish.ps1            # 看 main 编出了什么，不改动任何东西
powershell -NoProfile -ExecutionPolicy Bypass -File tools\publish.ps1 -Packages  # 新版本各建一个 Release：<id>-v<version>
powershell -NoProfile -ExecutionPolicy Bypass -File tools\publish.ps1 -Index     # 上传截图，生成索引、签名，替换 Release store-index 的两个资产
```

- 插件有图标时（`icon.png` 放在插件文件夹里，`plugin.json` 的 `icon` 写它的名字），包里的那个图标也附在同一个 Release 上，索引的 `icon` 指的就是它。
- 索引与签名必须成对：上传后会下载回来比对，任何一步失败就把原来那一对放回去。
- 版本已有 Release 的插件不重发，索引用的是那个 Release 里的包。要发新版本，先改 `plugin.json` 和 `Cargo.toml` 的版本。
- 索引是整个商店的，每次都包含所有插件。
- FinalTools 发新版后，把它的新功能写进 `store/front.json`，合并后再做一次 `-Index`：它自己的大图随商店列表发布，不随 FinalTools 更新。没有新插件版本时不用 `-Packages`。
- `-Index` 用的 `plugins/<id>/store/` 和 `store/` 是编出这些包的那个提交里的，不是本机的文件。截图先上传，索引后换，所以索引不会指到还没有的图。
- `-Packages` 与 `-Index` 分开，因为改接口版本时顺序是：插件包、FinalTools、索引。索引先换的话，还没更新的用户会看到装不了的版本。
- `-Index -SkipSign` 只生成索引，不签名也不上传。
- 签名密钥默认用 `op` 从所有者的 1Password 读，要当场确认。`-Op` 换成别的 1Password 登录（例如服务账号的启动脚本），`-KeyRef` 写那边的 `op://` 位置。读到的密钥和 FinalTools 里的公钥对不上时不会签。

### 发布用自己的一轮

不带 `-Run` 时，`publish.ps1` 只收 `main` 最新提交那轮的包，所以打包期间或打包完又有合并，就得重等一轮。发布时改为给自己启动一轮：

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tools\publish.ps1 -Start                   # 在 main 上启动，打印运行编号
gh run watch <编号> -R finalseries/FinalTools-plugins --exit-status                            # 等它跑完
powershell -NoProfile -ExecutionPolicy Bypass -File tools\publish.ps1 -Run <编号>              # 看这轮编出了什么，不改动任何东西
powershell -NoProfile -ExecutionPolicy Bypass -File tools\publish.ps1 -Run <编号> -Packages
powershell -NoProfile -ExecutionPolicy Bypass -File tools\publish.ps1 -Run <编号> -Index
```

- 先确认 `main` 的最新提交已经包含要发布的版本号（例如 `gh pr view <PR> --json mergeCommit`，再看它在 `git log origin/main` 里），再 `-Start`。它在 `main` 上手动启动一次 `ci.yml`（`workflow_dispatch`），打印这轮编的提交和标题；运行编号按启动者和启动时间找出来，不猜「最新一个」。
- 这轮的 concurrency 组是 `ci-workflow_dispatch-refs/heads/main`，合并触发的是 `ci-push-refs/heads/main`：之后再合并 PR 不会取消它，`released`、`package`、`packages` 照跑、照签名。
- 一轮要 12 台机器，组织同时只有 20 台，所以 `-Start` 会取消同一提交还没跑完的那个 push 运行（只取消提交完全相同的那一个），发布轮编的就是同一份。别人若在等默认的 `publish.ps1`，它找同一提交的成功运行时也会找到发布轮。
- 两轮发布同时启动会互相取消（同一个组）：有一轮还没跑完时 `-Start` 会拒绝；等它跑完，直接 `-Run` 它。在 Actions 页面重跑旧运行同样会取消正在跑的那轮。
- `-Run <编号>` 先核对那次运行：属于本仓库、工作流是 `.github/workflows/ci.yml`、分支 `main`、由 push 或手动触发、结论 success、提交等于 `main` 或是 `main` 的祖先，有一项不符就停。之后 Release 的 target、商店页面与截图、索引用的 `store/` 都用那次运行的提交，不和 `main` 最新提交混用；每个包的来源证明除了原有的检查，还必须写着这个提交（`gh attestation verify --source-digest`）。
- 指定的运行比商店旧时（任何插件的版本会变低，或商店里有的插件这轮没有包），`-Run` 停下并列出哪些，不发布。
- `main` 上有插件的新版本还不能给人用，又要发别的插件时，每一步都加 `-Keep <插件>`（几个就用逗号隔开）：它的新版本不建 Release，索引里仍是商店现有的那个包、页面和截图，页面取自那个包的来源证明写着的提交。没有合并进 `main` 就不需要它；长期不发的用 `UNRELEASED`。

想在本机看打包结果：

```sh
tools/pack.sh                                            # dist/packages/<id>-<version>.zip
cargo run -p ft-store -- verify dist/packages/*.zip      # 照安装器的规则检查
```

`tools/pack.sh` 也会用这些包生成 `dist/index.json` 和 `dist/images`，`store.json` 或 `store/front.json` 有问题在这里就会报错；只打包指定的几个插件时不看 `front.json`，因为专题里可能有别的插件。

`ft-store` 读包用的就是 FinalTools 安装器那个文件（`vendor/ft-plugin-store/zip.rs`），所以这里过的包安装器就收，这里拒的安装器也拒。索引的 1 MiB 上限量的是实际写出的字节（带缩进和结尾换行）。

## 工具的依赖

`ft-store` 不进任何插件：`serde`、`serde_json`、`serde_path_to_error`（报错时说出是哪一栏）、`sha2`、`miniz_oxide`（安装器那份读取器用它解压）、`png`（发布前把每张截图完整解码一遍）、`zip`（关默认特性，只开 `deflate-flate2`）和 `flate2`（纯 Rust 后端，`zip` 的 deflate 走它）。许可证都在 `deny.toml` 的允许清单内。
