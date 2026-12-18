# 商店格式与发布步骤

FinalTools 端安装器（FinalTools 仓库 PR 3）定下的索引与包格式，本仓库的 `ft-store` 工具照它产出。改格式先改安装器，再改这里。

## 插件包（zip）

- 文件名 `<id>-<version>.zip`，附在 tag 为 `<id>-v<version>` 的 Release 上。
- 条目只在 zip 根目录：没有文件夹条目，名称里没有 `/` 或 `\`。名称 1 到 128 字节的 ASCII 字母、数字、`.`、`_`、`-`，不以 `.` 开头；不分大小写不重复。
- 必含 `plugin.json`，以及它的 `entry` 所指的 `.wasm`（以 `\0asm` 开头）；`plugin.json` 写了 `icon` 就必含那个 `.png`（至多 1 MiB）。可以带 `LICENSE`、`README.md` 等。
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
      "version": "0.1.0",
      "author": "FinalTools",
      "description": "……",
      "api": 1,
      "keywords": ["tinyimg", "压缩图片"],
      "permissions": { "files": ["read", "write"], "net": ["api.tinify.com"] },
      "icon": "https://github.com/finalseries/FinalTools-plugins/releases/download/tinyimg-v0.1.0/icon.png",
      "package": {
        "url": "https://github.com/finalseries/FinalTools-plugins/releases/download/tinyimg-v0.1.0/tinyimg-0.1.0.zip",
        "size": 432929,
        "sha256": "9b7fd828…"
      }
    }
  ]
}
```

- `generated` 是 Unix 秒整数。
- `id`、`name`、`version`、`author`、`description`（可省）、`keywords`、`permissions`（可省）的规则同 `plugin.json`（`ft_plugin_core::manifest`），而且**必须和包内 `plugin.json` 逐字相等**，否则 FinalTools 拒装。`api` 是该 `plugin.json` 的 `api`。`id` 不可重复。未知字段忽略。
- `package.url` 与 `icon` 必须是 `https://github.com/finalseries/FinalTools-plugins/releases/download/<tag>/<file>`，恰好两段，每段 1 到 128 字节的 ASCII 字母、数字、`.`、`_`、`-`，不以 `.` 开头，没有查询串或片段。`size` 1 字节到 64 MiB；`sha256` 是 zip 的 SHA-256，64 位小写十六进制。

## index.json.sig

base64（标准字母表、补等号）的 64 字节 `r‖s` ECDSA P-256 签名，签的是 `SHA-256(index.json 发布的原始字节)`，不做任何正规化；可带一个结尾换行，至多 1 KiB。密钥与 `FinalTools-update.json` 的同一把，由开发员的发布脚本签；本仓库的工具不碰密钥。

## 发布一个插件

在仓库根目录：

```sh
# 1. 编 wasm 模块（release，LTO，strip 见根 Cargo.toml）
cargo build -p tinyimg --release --target wasm32-unknown-unknown

# 2. 打包：plugin.json、模块（改名为 entry 所写的名字）、许可证
cargo run -p ft-store -- pack --plugin plugins/tinyimg \
    --wasm target/wasm32-unknown-unknown/release/tinyimg.wasm \
    --extra LICENSE-MIT --extra LICENSE-APACHE --out dist

# 3. 照安装器的规则自检
cargo run -p ft-store -- verify dist/tinyimg-0.1.0.zip

# 4. 建 Release `tinyimg-v0.1.0`，把 dist/tinyimg-0.1.0.zip 作为资产上传（有 icon 就一并上传）

# 5. 用商店里**所有**插件的包生成索引（索引是整个商店的，不是单个插件的）
cargo run -p ft-store -- index --out dist/index.json dist/*.zip

# 6. 发布脚本签名，得到 dist/index.json.sig；把两个文件替换到 Release `store-index` 的资产
```

`pack` 写出的名字就是 `<id>-<version>.zip`；`index` 由此推出 tag 与下载网址，所以第 4 步的 tag 和文件名要和它一致。`verify` 和 `index` 用的是 FinalTools 安装器那份 zip 读取器的移植（`tools/store/src/zipread.rs`，来源提交写在文件头），所以这里过的包安装器就收、这里拒的安装器也拒：zip64 标记或额外字段、多卷、加密、其他压缩方法、只差大小写的重名、解压比超过 100 倍（用乘法判断，100.5 倍也拒）、大小或 CRC 对不上，都在这里挡下。索引的 1 MiB 上限量的是实际写出的字节（带缩进和结尾换行）。

## 工具的依赖

`ft-store` 是原生执行档，不进 wasm：`serde`、`serde_json`、`sha2`、`zip`（关默认特性，只开 `deflate-flate2`）和 `flate2`（纯 Rust 后端，`zip` 的 deflate 走它；它本来就在 `png` 之下）。授权都在 `deny.toml` 的允许清单内。
