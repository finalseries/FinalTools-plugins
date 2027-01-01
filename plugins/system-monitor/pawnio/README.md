# PawnIO

处理器温度要用的驱动程序，原样附带，没有修改。为什么需要它、装在哪里、能做什么，见 [SPEC-ADAPTATIONS.md](../../../SPEC-ADAPTATIONS.md) 的 C19。

| 文件 | 来源 | SHA-256 |
|---|---|---|
| `PawnIO_setup.exe` | [PawnIO.Setup 2.2.0](https://github.com/namazso/PawnIO.Setup/releases/tag/2.2.0)，作者签名的安装程序 | `1f519a22e47187f70a1379a48ca604981c4fcf694f4e65b734aaa74a9fba3032` |
| `IntelMSR.bin` | [PawnIO.Modules 0.2.12](https://github.com/namazso/PawnIO.Modules/releases/tag/0.2.12)，作者签名的模块 | `30a5a302283de1e080dfee99e686eca91d7e53e911095cb91a320fb961f1ce12` |
| `AMDFamily17.bin` | 同上 | `dae74615761b78bdf064dfb3e136252ddcc6fc727d88f14738d0e5800d427a91` |
| `PawnIO.Modules-0.2.12.tar.gz` | 上面两个模块的源码 | |

`src/heat/setup.rs` 的测试核对这三个校验和，所以不会在不知情的时候换掉。

## 许可

- **安装程序**：作者在 [PawnIO.Setup issue #13](https://github.com/namazso/PawnIO.Setup/issues/13) 里写明，没有修改过的官方安装程序可以随其他软件一起分发。
- **模块**：LGPL-2.1，全文在 [LICENSE-PAWNIO-MODULES](../LICENSE-PAWNIO-MODULES)，随插件包附带。源码就是上面的压缩档；驱动只接受作者签名的模块，所以这里没有自己编译。

## 更新

1. 从上面两个发布页下载新版，核对安装程序的签名。
2. 换掉文件与源码，改这里和 `src/heat/setup.rs` 的校验和。
3. 模块的函数名或参数如果变了，改 `src/heat/driver.rs`。
4. 在虚拟机里重新走一遍安装、读取、移除（`docs/system-monitor-redesign.md`）。
