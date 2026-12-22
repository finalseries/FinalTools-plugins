# FinalTools 插件

[FinalTools](https://github.com/finalseries/FinalTools) 的官方插件商店。

- 插件用 Rust 编写，编译成 WebAssembly，在 FinalTools 的沙盒里运行：只能读取你交给它的文件，只能连接它在 `plugin.json` 里声明的网域。
- `index.json` 是商店的索引，用 FinalTools 的发布密钥签名；FinalTools 只安装签名与 SHA-256 都验证通过的插件。
- 上架方式：对本仓库开 Pull Request，经审核合并后发布。

插件格式见 FinalTools 仓库的 `docs/08-plugins/design.md`；本仓库的索引与插件包格式、发布步骤见 [`docs/store.md`](docs/store.md)。

## 仓库布局

```
plugins/<id>/        每个插件一个 crate：plugin.json、src/、README.md
crates/              插件之间共用的库（tinyimg-core：纯 Rust 图片压缩）
vendor/              从 FinalTools 复制的 ft-plugin-core、ft-plugin-guest 与测试用的 ft-plugin-host（来源见各自 SOURCE.md）
tools/store/         ft-store：打包、校验插件包，生成 index.json（不签名）
testdata/            生成的测试图片与生成脚本
```

## 插件

| 插件 | 说明 |
| --- | --- |
| [AI 生图](plugins/imagegen/) | 用你自己的 OpenAI API 密钥生图，一次最多 8 张；可以拖入参考图，也可以拿生成的图继续改 |
| [TinyImg](plugins/tinyimg/) | 本机压缩 PNG、JPG、WebP；可选用你自己的密钥使用 Tinify 压缩服务 |

## 开发

需要稳定版 Rust（最低 1.100）与 `wasm32-unknown-unknown` 目标（`rustup target add wasm32-unknown-unknown`）。

```sh
cargo test --workspace                                         # 逻辑测试在原生跑
cargo build -p tinyimg --release --target wasm32-unknown-unknown
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo deny check                                               # 许可证与来源（deny.toml 与 FinalTools 相同）
```

插件里不能有 git 依赖；新的依赖要在 `deny.toml` 的许可证允许清单内。

## 许可证

除各插件目录另有说明外，本仓库以 MIT 或 Apache-2.0 双许可证发布，见 `LICENSE-MIT` 与 `LICENSE-APACHE`。
