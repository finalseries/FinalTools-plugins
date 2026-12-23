# Roon 控制

不打开 Roon，也能看正在播放的歌曲和封面，搜索并播放专辑和歌曲，暂停、切歌、随机、循环，切换播放区域，调每个设备的音量。

在输入框打 `roon`（或 `音乐`）打开面板。需要插件接口版本 2 的 FinalTools，以及同一个局域网里开着的 Roon Server。

本插件不是 Roon Labs 的产品。

## 第一次使用

1. 打开面板，插件会自动寻找 Roon Server。有好几台时选一台；找不到时填它的地址，例如 `192.168.1.10:9330`，不写端口就用 9330。
2. 在 Roon 的「设置 → 扩展」里，在「FinalTools」旁边按「启用」。面板会自动继续，以后不用再按。

在 Roon 里取消启用之后，下次打开面板会重新等你启用。

找不到 Roon Server 时，先看它和这台电脑是不是在同一个网段。Roon Server 装在 Docker 的桥接网络里，或者在另一个 VLAN 时，自动寻找不到，要填地址。

## 面板

| | |
| --- | --- |
| 播放区域 | 只有一个，或只有一个在播放时，直接显示它；否则由你选，选过会记住。记的是区域里的设备，所以在 Roon 里重新分组后，仍然跟着那个设备 |
| 搜索 | 打 `roon` 再接着打要找的，按「搜索」；或者在面板的搜索栏里打字按 Enter。Roon 要一秒左右才有结果。点一行进去，最后选「立即播放」「下一首播放」「加入队列」等，在正在显示的区域播放 |
| 随机、循环、Roon Radio | 按一下切换；循环依次是关、全部、单曲 |
| 音量 | 每个设备一行，一次一格。按一下之后，等 Roon Server 报告新的音量（最多两秒）才接受下一下，所以按得太快会漏掉几下，但不会突然变得很响。分成一组的设备各调各的。不会超过在 Roon 里设的舒适上限和安全上限；已经超过时只能往下调 |
| 固定音量的设备 | 不显示音量，Roon 也调不了它 |
| 不能暂停的内容（例如电台） | 显示「停止」 |

选中的设备不见了，就回到选择区域，不会自动去控制另一个。

## 它连接什么

- 打开面板时，向局域网询问有哪些 Roon Server（UDP 9003，组播和广播），然后只和选中的那一台连线（明文 WebSocket，这是 Roon 扩展的连接方式）。不连接互联网。
- 关掉面板就断线，插件也结束；只是收起窗口时会继续。
- 记住的有：用过的 Roon Server 的编号、地址和它发的授权码，以及选中的设备。由 FinalTools 加密保存，随插件一起移除。

## 开发

```sh
cargo test -p roon --lib            # 逻辑测试，用测试里的 Roon Server
cargo test -p roon --test host      # 编译发行版程序，用 FinalTools 自己的宿主运行
```

| 文件 | |
| --- | --- |
| `src/sood.rs` | 寻找 Roon Server |
| `src/socket.rs` | WebSocket 客户端。只用标准库：Windows 自带的客户端在有线程等待时关不干净，要等 Roon Server 回应关闭，而它不回应 |
| `src/moo.rs` | 消息的格式 |
| `src/link.rs` | 和 Roon Server 来往的那个线程：连接、注册、订阅、执行、重连 |
| `src/browse.rs` | 搜索：问什么、怎么读结果 |
| `src/zones.rs` | 播放区域、设备与音量 |
| `src/panel.rs` | 面板 |

依据：Roon 的 [API 说明](https://roonlabs.github.io/node-roon-api/)，roon-rs 项目的两份[协议说明](https://github.com/shin1ohno/roon-rs/tree/HEAD/docs/protocols)（只用文档，没有用它或其他 Roon 程序的源码），RFC 6455，以及对一台 Roon Server 2.75 的实测。
