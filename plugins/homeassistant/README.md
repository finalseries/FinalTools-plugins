# Home Assistant

开关和查看你自己 Home Assistant 里的设备。打 `ha 客厅灯` 按 Enter 就开关；也可以换成独立的大窗口，按区域看全家的设备和传感器。

在输入框打 `ha`（或 `homeassistant`、`智能家居`）打开面板。需要插件接口版本 2 的 FinalTools，以及 2024.4 或更新的 Home Assistant。

本插件不是 Home Assistant 官方的产品。

## 第一次使用

1. 打开面板，按「登录」。大窗口会自动寻找局域网里的 Home Assistant；找不到就填它的地址，例如 `192.168.1.10:8123` 或 `https://ha.example.com`。
2. 浏览器会打开你的 Home Assistant 登录页。登录之后大窗口自动继续。

浏览器登录不了时，可以在 Home Assistant 的「个人资料 › 安全」里建一个长期访问令牌，复制它，在大窗口填好地址后按「用复制的令牌」。

不加密的 `http` 只接受局域网里的地址。从外面连接要用 `https`，证书由 Windows 判断。

## 小面板

| | |
| --- | --- |
| 搜索 | 按设备名、区域、类别或实体 ID 找，不分简体和繁体，Enter 对第一个执行它的主要动作，按钮上写着是什么 |
| 直接执行 | 打 `ha 客厅主灯` 再按 Enter：只有确定是哪一个（只找到一个，或名字完全相同）才会直接执行，否则先列出来 |
| 没有打字 | 先列收藏；没有收藏就列第一个区域。上面可以换成别的区域、场景或传感器 |
| 更多 | 亮度、色温、风速、温度、模式、窗帘位置、音量，以及收藏 |
| Assist | 最后一行把整句话交给 Home Assistant 的语音助理，`Ctrl+J`。选了才会发送 |

## 大窗口

`Ctrl+O` 在小面板和大窗口之间互换，会记住上次用哪一种。

- 左边是收藏、各区域（附温度和亮着几盏灯）、没有区域的设备、场景和脚本、传感器、所有实体。
- 右边每个设备一张卡片，可以直接开关和调整。把鼠标移到卡片上，点星星就收藏。离线的设备收在最下面，按一下才列出来。
- 「所有实体」是一张表，可以搜索、按类别筛选，也可以列出隐藏和诊断类的。
- `Ctrl+F` 搜索，`↑` `↓` 换区域，`Ctrl+B` 在浏览器打开 Home Assistant，`Ctrl+W` 关闭。

这里需要自己的窗口：列表的一行放不下开关和滑块，而且全家的状态会想一直开在旁边看，面板做不到。

## 要再确认一次的

开锁，以及打开车库门、大门和房门：要再按一次才执行，按着 Enter 不放不算。上锁和关门不用。

警报，以及要密码的锁，只显示状态，请在 Home Assistant 里操作。

## 还没有的

摄像头画面、历史曲线、全局快捷键、通知，以及你在 Home Assistant 里做的仪表板。

## 它连接什么

- 只连接你选的那一台 Home Assistant（WebSocket 和 HTTP）。寻找时会向局域网询问（mDNS）。
- 面板或大窗口开着时才连接，两个都关掉就结束，不在后台运行。
- 登录信息按 Windows 账户加密，保存在插件自己的文件夹里（`account.bin`）；收藏和用哪种界面在 `chosen.json`。
- 大窗口的「退出登录」会通知 Home Assistant 作废这次登录，并删掉 `account.bin`。你自己建的长期访问令牌不会作废，请在 Home Assistant 里删。

## 开发

```sh
cargo test -p homeassistant --lib            # 逻辑和窗口，用测试里的 Home Assistant
cargo test -p homeassistant --test host      # 编译发行版程序，用 FinalTools 自己的宿主运行
```

| 文件 | |
| --- | --- |
| `src/login.rs` | 寻找 Home Assistant，浏览器登录（OAuth 2，有 PKCE 时用它），换令牌 |
| `src/link.rs` | 一条连接：状态、动作、Assist、断线重连 |
| `src/home.rs` | 实体是什么、怎么样、能做什么 |
| `src/panel.rs` | 小面板 |
| `src/window/` | 大窗口 |
| `src/net.rs`、`tls.rs`、`socket.rs`、`http.rs` | 网络。证书交给 Windows 判断 |
| `tests/house/` | 测试用的 Home Assistant |

看大窗口而不用真的 Home Assistant：设 `FT_HOUSE` 为一个空文件夹，执行 `cargo test -p homeassistant --test host -- --ignored a_house`，一分钟内用 `homeassistant-plugin.exe --window <那个文件夹>` 打开。

图标来自 [Material Design Icons](https://github.com/Templarian/MaterialDesign-SVG)（Apache 2.0，见 `LICENSE-material-design-icons`）。
