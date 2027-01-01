# Home Assistant

开关和查看你自己 Home Assistant 里的设备。打 `ha 客厅灯` 按 Enter 就开关；打开就能按区域看全家的设备和传感器，都在 FinalTools 的面板里。

在输入框打 `ha`（或 `homeassistant`、`智能家居`）打开面板。需要插件接口版本 2 的 FinalTools，以及 2024.4 或更新的 Home Assistant。

本插件不是 Home Assistant 官方的产品。

## 第一次使用

1. 打开面板，它会自动寻找局域网里的 Home Assistant。找到了就按 Enter；找不到就在输入框打它的地址，例如 `192.168.1.10:8123` 或 `https://ha.example.com`，再按 Enter。
2. 浏览器会打开你的 Home Assistant 登录页。登录之后面板自动继续。面板挡住浏览器时，按 FinalTools 的快捷键先收起它，登录不会中断。关掉面板则会取消登录。

浏览器登录不了时，可以在 Home Assistant 的「个人资料 › 安全」里建一个长期访问令牌，按「用长期访问令牌」，贴在那一页里。贴上的内容不会显示出来。不要把令牌贴在 FinalTools 最上面的输入框，那里看得见。

不加密的 `http` 只接受局域网里的地址。从外面连接要用 `https`，证书由 Windows 判断。

## 面板

左边是收藏、各区域（附温度和亮着几盏灯）、没有区域的设备、场景和脚本、传感器、所有实体。右边是那里的设备，下面是传感器，状态即时更新。

| | |
| --- | --- |
| 直接执行 | 打 `ha 客厅主灯` 再按一次 Enter：只有确定是哪一个（只找到一个，或名字完全相同）才会直接执行，否则先列出来，再按 Enter 执行第一个 |
| 搜索 | 打字就是搜索：按设备名、区域、类别或实体 ID 找，不分简体和繁体。选中的那一个写着 Enter 会做什么 |
| 开关 | 点一下设备就执行它的主要动作。只能看的，点了显示详情 |
| 调节 | 点右边的箭头，或选中后按 Tab：亮度、色温、风速、温度、模式、窗帘位置、音量、上一首和下一首、自动化要不要自己运行 |
| 收藏 | 把鼠标移到设备上点星星，或选中后按 `Ctrl+D`。有收藏时打开就先看到它们 |
| 关掉这里的灯 | 区域里有灯亮着时，在右上角 |
| 离线的设备 | 收在最下面，按一下才列出来 |
| 所有实体 | 一张表，可以搜索、按类别筛选，也可以列出隐藏和诊断类的 |
| Assist | `Ctrl+J` 把整句话交给 Home Assistant 的语音助理；什么都没找到时按 Enter 也是。选了才会发送 |

| 键 | |
| --- | --- |
| `↑` `↓` | 换地方；有搜索结果时选结果；调节时改数值 |
| `→` `←` | 进到设备里选，再往左就回到左边 |
| `Enter` | 开关选中的设备，没有选就是第一个结果 |
| `Tab` | 打开调节，再按换下一项 |
| `Esc` | 返回上一层：确认、菜单、调节、地方。没有上一层时关掉面板 |
| `Ctrl+B` | 在浏览器打开 Home Assistant，也在左下角的菜单里 |

Windows 关掉动画效果时，面板里也不会有动画。

旧版 FinalTools 的面板放不下这个窗口，会改用列表：同样能搜索、开关、调节、收藏和登录，场景、传感器和各区域从上面选；没有「所有实体」那张表。

## 设置

「管理中心 › 我的扩展 › Home Assistant」：看登录的是哪一台，退出登录。需要比 0.17.0 更新的 FinalTools；更早的版本没有这一页，「退出登录」在面板左下角的菜单里。连不上、或登录失效时，面板里也能直接退出或重新登录。

## 要再确认一次的

开锁，以及打开车库门、大门和房门：要再按一次才执行，按着 Enter 不放不算。上锁和关门不用。

警报，以及要密码的锁，只显示状态，请在 Home Assistant 里操作。

## 还没有的

摄像头画面、历史曲线、全局快捷键、通知，以及你在 Home Assistant 里做的仪表板。

## 它连接什么

- 只连接你选的那一台 Home Assistant（WebSocket 和 HTTP）。寻找时会向局域网询问（mDNS）。
- 面板开着时才连接，关掉就结束，不在后台运行。
- 登录信息按 Windows 账户加密，保存在插件自己的文件夹里（`account.bin`）；收藏在 `chosen.json`。
- 「退出登录」会通知 Home Assistant 作废这次登录，并删掉 `account.bin`。你自己建的长期访问令牌不会作废，请在 Home Assistant 里删。

## 开发

```sh
cargo test -p homeassistant --lib            # 逻辑和界面，用测试里的 Home Assistant
cargo test -p homeassistant --test host      # 编译发行版程序，用 FinalTools 自己的宿主运行
```

| 文件 | |
| --- | --- |
| `src/login.rs` | 寻找 Home Assistant，浏览器登录（OAuth 2，有 PKCE 时用它），换令牌 |
| `src/link.rs` | 一条连接：状态、动作、Assist、断线重连 |
| `src/home.rs` | 实体是什么、怎么样、能做什么 |
| `src/sign_in.rs`、`token.rs` | 登录的步骤，和贴令牌的那一页 |
| `src/app.rs`、`plugin.rs` | 程序：和 FinalTools 说话的线程，和画窗口的线程 |
| `src/window/` | 放在 FinalTools 面板里的窗口 |
| `src/panel.rs` | 给旧版 FinalTools 的列表面板 |
| `src/net.rs`、`tls.rs`、`socket.rs`、`http.rs` | 网络。证书交给 Windows 判断 |
| `tests/house/` | 测试用的 Home Assistant |

看界面而不用真的 Home Assistant，也不会有窗口跳到桌面上：设 `FT_LOOK` 为一个文件夹，执行 `cargo test -p homeassistant --lib -- --ignored pictures`，每个画面的深色和浅色图片会写在那里。英文的再设 `FT_PLUGIN_LANGUAGE=en`；商店的图由 `tools/shots/hosted.py` 从这些图做出。

图标来自 [Material Design Icons](https://github.com/Templarian/MaterialDesign-SVG)（Apache 2.0，见 `LICENSE-material-design-icons`）。
