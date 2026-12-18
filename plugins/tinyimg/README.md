# TinyImg

把拖进来的 PNG、JPG、WebP 图片压小，存成同一文件夹里的 `<名>.min.<扩展名>`，不覆盖原文件。

在输入框打 `tinyimg`（或 `压缩图片`）打开面板；在关键字后面打一个数字就是 JPEG 质量，例如 `tinyimg 70`。

## 本机压缩（默认，不联网）

压缩核心在 `crates/tinyimg-core`，纯 Rust，和插件一起编进 wasm：

| 格式 | 有损（默认） | 无损 |
| --- | --- | --- |
| PNG | 超过 256 色的图片量化成 256 色调色盘（NeuQuant），半强度 Floyd-Steinberg 抖动；256 色以内的图片走无损路径 | 像素不变：能用灰阶就不用三通道，全不透明就去掉 alpha，256 色以内用 1/2/4/8 位调色盘；七种滤波器先用低等级 deflate 排名，前两名再用最高等级编一次，取小的；所有辅助块（文字、时间、gamma、色彩描述）都不写 |
| JPEG | 按质量重新编码（默认 80），EXIF 方向先转到像素上再编；灰阶图只编一个分量 | 不动（JPEG 没有无损缩小的办法） |
| WebP | 无损重编（纯 Rust 没有有损 WebP 编码器）；有损 WebP 重编只会更大，于是「已经够小」 | 同左 |

输出只有比原文件小时才算数，否则显示「已经够小，不用压缩」。「体积：最小（慢）」会在 PNG 上多跑一次 zopfli，慢好几倍，再小几个百分点。

限制：不支持动画 PNG/WebP；16 位 PNG 只能有损；上限 4000 万像素。

## Tinify 云端模式（可选）

面板上把「云端」打开、填入**你自己的** Tinify API 密钥（在 tinify.com 申请，免费额度每月 500 次）后，图片会上传到 Tinify 的服务器压缩，最多保留 48 小时；没有密钥时仍在本机压缩。插件不内置任何密钥，只连 `api.tinify.com`（`plugin.json` 里声明的唯一网域）。

- 上传：`POST https://api.tinify.com/shrink`，HTTP Basic（用户名 `api`，密码是密钥），正文是图片字节；回 `201 Created`，`Location` 头是结果地址。
- 下载：`GET` 那个地址，同样的认证，正文是压好的图片。
- `Compression-Count` 头是这把密钥本月的用量，面板上显示。
- 401 密钥无效、415 格式不支持、429 本月额度用完或请求太快、5xx 暂时出错，都在该文件那一行写明。

条款：<https://tinypng.com/terms>。本插件不是 Tinify 的产品，不使用其商标，只是「可使用 Tinify 压缩服务」。

## 开发

```sh
cargo test -p tinyimg-core -p tinyimg                       # 原生跑逻辑测试
cargo build -p tinyimg --release --target wasm32-unknown-unknown
cargo run -p tinyimg-core --release --example compare       # testdata/ 五张图的压缩比较
```

`testdata/` 里的五张图由 `testdata/generate.py` 生成（固定种子，只需要 Pillow），不涉及任何人的版权。
