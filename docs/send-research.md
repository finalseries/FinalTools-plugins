# 外链传文件插件：可行性研究（2026-12-29）

状态：**第一版已写好（`plugins/sendlink`）：用 FinalTools 账号发**。接自己的 Erugo 或 R2 还没做。目标是像 WeTransfer 那样：拖进文件，得到一条链接，对方用浏览器就能下载。

## 结论

能做，插件用 Rust 写。默认传到所有者的服务器（见下一节），之后再支持接自己的两种地方：

1. **自架的 [Erugo](https://github.com/ErugoOSS/Erugo)**。有下载页、密码、次数限制，能断点续传，之后还能延长有效期。
2. **自己的 Cloudflare R2**。不用架服务器，分块上传，断了只补没传完的块。链接最长 7 天，没有下载页，不能加密码或限次数。

R2 不支持的选项到时不显示。

**[Send](https://github.com/timvisee/send) 不做**（所有者 2026-12-29 决定）：它不能断点续传，大文件断线就要从头传，免架设和本机加密补不回这个缺点。下面的实测和协议留作记录。

WeTransfer 自己的公开 API 已在 2022-05-31 关闭，不能接。

## 默认的存放地方（所有者 2026-12-29 改定）

默认传到所有者的服务器，用 FinalTools 账号（yohaneowo.com 账号）登录；有自己服务器的人也可以接自己的 Erugo 或 R2。上面的两步是「接自己的」部分。默认这条先做，三个部分是：

- **网站**（已写好，还没开放）：凭账号开始一次上传、每人限额、下载页、延长与删除。文件存所有者名下的 R2（2026-12-29 决定），总量不超过 10 GB，留在免费额度内：分块上传能续传，下载不经过他的服务器。R2 自己不会在 10 GB 停下，要由网站在每次上传前预留空间，没传完的也算。全站 9.5 GB、每人 2 GB、默认留 3 天最长 7 天；满了就删旧的腾出空位。
- **主程序**（FinalTools PR #337、#345，已合并）：画票的 `ticket` 组件；登录 token 不直接给插件，由主程序换一张只能用来发文件、很快过期的凭证，第一次先问使用者。
- **插件**（`plugins/sendlink`）：行为写在它的 README。
- Erugo 不适合做默认：它有自己的一套账号；2026-12-29 搜它的源码，没找到每人限额。

## 实测

2026-12-29 用一个 Node 小脚本按协议走了一遍：2 MB 随机内容，加密、上传、读元数据、下载、解密、查下载次数、删除。

| 站 | 上传 | 下载后内容一致 | 查次数 | 删除后 |
| --- | --- | --- | --- | --- |
| send.vis.ee | 成功 | 是 | 正确 | 404 |
| send.adminforge.de | 成功 | 是 | 正确 | 404 |
| send.cyberjake.xyz | 成功 | 是 | 正确 | 404 |

[公共站列表](https://github.com/timvisee/send-instances)的 20 个站里，13 个当天对 `/config` 有正常回应。

没测的：大文件、密码、多文件、收件人的网页、中国大陆能不能连。

### 几个站的限制（`/config` 当天的回应）

| 站 | 单次上限 | 最长保留 | 最多下载 |
| --- | --- | --- | --- |
| send.cyberjake.xyz | 10 GiB | 30 天 | 100 次 |
| send.adminforge.de | 8 GiB | 7 天 | 1000 次 |
| send.mni.li | 8 GiB | 7 天 | 25 次 |
| upload.nolog.cz | 5 GiB | 14 天 | 500 次 |
| send.vis.ee | 2.5 GiB | 3 天 | 20 次 |

列表页写的和实际不完全一样，所以插件要读 `/config`，不能写死。

## Send 的协议

1. 生成 16 字节密钥，用 HKDF-SHA-256 推出文件、元数据、认证三种密钥。
2. 连 `wss://<站>/api/ws`，先送一段 JSON：加密的元数据、认证密钥、`timeLimit`（秒）、`dlimit`（次数）。
3. 服务器回 `id`、`url`、`ownerToken`。接着送加密内容（RFC 8188，每段 64 KiB，AES-128-GCM），最后送一个 0 字节，等 `ok`。
4. 分享链接是 `url#<密钥>`。`#` 后面的部分浏览器不会发给服务器。

凭 `ownerToken` 可以查次数和剩余时间、改次数、加密码、删除。

要对用户写明的：

- **有效期传完就不能改**，服务器没有这个接口。下载次数可以改。
- **密码只是服务器的门**，不参与加密。拿到完整链接的人没有密码就下载不了，但这靠服务器把关。
- 服务器看不到文件名和内容，看得到大小、时间和 IP 地址。
- 多个文件直接接在一起传，收件人的网页会打包成 zip。官方网页默认最多 64 个；文件夹结构能不能保留还没查。
- 收件人用 Safari 或手机版 Firefox 时，网页会把整个文件放进内存再保存，大文件可能失败。
- 收件人的网页有简体和繁体中文。

## Erugo 的 API

- 用户在网页里建一个令牌贴进插件。令牌可以只给 `shares:create`、`shares:read`、`shares:manage`。
- `GET /api/v1/me` 给出大小与有效期上限；大文件走 tus 续传；`POST /api/v1/shares` 建分享，一次最多 500 个文件。
- 可以延期、限次数、立刻过期、删除，这些 Send 做不到或只做到一部分。
- 没有端到端加密的说明：要当作服务器管理员看得到文件。
- 这套 API 是 2026-12 才加的：v0.5.2 有，v0.4.3 和 v0.3.5 的源码里没有它的文档。插件要先问 `/me`，旧版服务器就请用户升级。

没有架服务器实测。

## 在 FinalTools 里怎么做

| 需要 | 现状 |
| --- | --- |
| 界面 | 功能上现有面板组件够用：`DropZone`（会给出文件路径）、`Choice`、`TextField`、`List`、`Progress`。但画不出选定的「一张票」（缺口、条码进度、撕开）。所有者 2026-12-29 决定先在主程序补：FinalTools PR #337 加了 `ticket` 组件，把现有面板组件排成票，随 0.16.0 发布 |
| 网络 | 不能用宿主的 `http`：一次请求的内容最多 256 MB，方法只有 GET、POST、PUT（tus 要 PATCH 和 HEAD），也没有上传进度。插件自己连 |
| HTTPS | 从 Home Assistant 插件的 `http.rs`、`tls.rs` 改，证书由 Windows 验证。要加 tus 续传和边读边送 |
| 关掉面板后继续传 | 要 `background: true`，否则面板一关就中断。LocalSend 也是这样 |
| 记录 | 没传完的进度在面板关着时也要存，所以存在插件自己的文件夹，按 Windows 账户加密，不能明文存 |

## 第一版做什么

- 拖入或选择文件，选有效期、下载次数、密码。上限按服务器 `/me` 的回应给。
- 断线后自动接着传；关掉面板也继续传，输入栏末端显示进度圆环。
- 传完自动复制链接。面板关着时不动剪贴板，点一下圆环才复制。
- 「我发过的」：剩余时间、已下载几次、复制链接、延长、删除。

先不做：点对点直传、收件（让别人传给你）、发邮件。

局域网里的传送仍用 LocalSend 插件。

## 其他项目

| 项目 | 许可证 | 结论 |
| --- | --- | --- |
| [Pingvin Share X](https://github.com/smp46/pingvin-share-x) | BSD-2 | 源码里没看到 API 令牌，要用账号登录，先不接 |
| [Gokapi](https://github.com/Forceu/Gokapi) | AGPL-3.0 | 有 REST API 和端到端加密，有人要再接，不用它的代码 |
| [Plik](https://github.com/root-gg/plik) | MIT | 同类，自架 |
| [PsiTransfer](https://github.com/psi-4ward/psitransfer) | BSD-2 | tus 续传，没有端到端加密 |
| [FileCodeBox](https://github.com/vastsa/FileCodeBox) | LGPL-3.0 | 取件码的做法可以参考 |
| [iroh](https://github.com/n0-computer/iroh) / [sendme](https://github.com/n0-computer/sendme) | MIT 或 Apache-2.0 | 双方要同时在线，sendme 还要对方装软件 |
| [Palmr](https://github.com/kyantech/Palmr)、[Pingvin Share](https://github.com/stonith404/pingvin-share) | Apache-2.0、BSD-2 | 已停止维护 |

## 还要决定

1. **名称和图标**。现在用「发链接」和一个临时图标。定下来之前 `plugins/sendlink/UNRELEASED` 让它不会被打包和发布。
2. **接自己的 Erugo 时，测试用的放哪台机器**。动手前要用真的 Erugo 实测：大文件传到一半断线再续传、多文件、密码、过期后再延长。
