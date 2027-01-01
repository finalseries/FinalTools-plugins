# ES-DE 的主机清单

没装 ES-DE 的人（有没有 EmuDeck 都一样），用这里的清单认出每台主机的文件夹、文件格式和模拟器。自己装的模拟器放在哪里都有可能，所以也按清单里的程序名去找。装了 ES-DE 的，用他自己那一份。

- `es_systems.xml`、`es_find_rules_portable.xml`，和插件文件夹里的 `LICENSE-ES-DE`：[ES-DE](https://gitlab.com/es-de/emulationstation-de) v3.4.1 的原档（`resources/systems/windows`），MIT 授权。只改了一处：`amstradcpc` 和 `gx4000` 的 `.tap .TAR` 是笔误，改成 `.tap .TAP`。
- `emudeck.xml`：自己写的，补上 EmuDeck 放在别处的几个模拟器。

换新版时，三个文件一起从同一个版本下载，再跑 `cargo test -p retro`。
