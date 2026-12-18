# FinalTools 插件

[FinalTools](https://github.com/finalseries/FinalTools) 的官方插件商店。

- 插件用 Rust 编写，编译成 WebAssembly，在 FinalTools 的沙盒里运行：只能读取你交给它的文件，只能连接它在 `plugin.json` 里声明的网域。
- `index.json` 是商店的索引，用 FinalTools 的发布密钥签名；FinalTools 只安装签名与 SHA-256 都验证通过的插件。
- 上架方式：对本仓库开 Pull Request，经审核合并后发布。

插件格式见 FinalTools 仓库的 `docs/08-plugins/design.md`。

## 许可证

除各插件目录另有说明外，本仓库以 MIT 或 Apache-2.0 双许可证发布，见 `LICENSE-MIT` 与 `LICENSE-APACHE`。
