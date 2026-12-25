# Home Assistant 插件：可行性研究（2026-12-25）

状态：**研究完成，还没动手**。

## 结论

能做，不需要改 FinalTools，也不需要在 Home Assistant 里装任何东西。建议有两种界面：小面板打 `ha 客厅灯` 按 Enter 就开关；大窗口按区域看全家的设备和状态。第一版不常驻后台。

- 用 Home Assistant 官方的 WebSocket API：一条连接就够读状态、收变化、执行动作和使用 Assist。
- 登录走浏览器，不用自己去复制密钥。
- 连接部分可以从 Roon 插件的 `socket.rs` 改。主要的新工作是登录、HTTPS，以及大窗口。

## 第一版做什么

| | |
| --- | --- |
| 搜索 | 按设备名和区域找，Enter 对第一个执行它的主要动作 |
| 没打字时 | 先列收藏，再按区域列设备 |
| 开关 | 灯、开关、风扇、`input_boolean` |
| 细调 | 灯的亮度和色温、窗帘的位置、空调的温度和模式、播放器的播放和音量 |
| 执行 | 场景、脚本、自动化、按钮 |
| 只看 | 传感器：温度、湿度、门窗、电量等 |
| Assist | 列表最后一行「让 Home Assistant 执行这句话」，选了才发送，显示它的回答 |

### 大窗口

做法同汇率插件：独立的 GPUI 窗口，`Ctrl+O` 和小面板互换，记住上次用哪一种。

- 左边：搜索、收藏、各区域（附温度和亮着几盏灯）、场景和脚本、传感器、所有实体。
- 右边：选中那一项的卡片。灯有开关和亮度滑块，空调有加减，窗帘有开停关，传感器只显示数值。状态即时更新。
- 「所有实体」是一张可以搜索和按类别筛选的表，隐藏和诊断类的也能打开来看。
- 不照搬使用者在 Home Assistant 里做的仪表板：里面的卡片很多是网页写的，这里画不出来。放一个「在浏览器打开」。

README 要求能用面板就用面板。这里需要窗口的理由：列表的一行放不下开关和滑块，而且这种画面会想一直开在旁边，面板做不到。

代价：多了 `gpui`（汇率和编辑器已经在用，没有新的外部依赖），程序会变大，窗口开着时插件一直运行。

**开锁、开车库门、解除警报**：按 Enter 不会直接执行，要在面板里再按一次确认；上锁、关门不用。警报和需要密码的锁第一版只显示状态。

**先不做**：摄像头、历史曲线、全局快捷键、把 Home Assistant 的通知显示在电脑上、把电脑状态报给 Home Assistant。后三项要常驻后台，等第一版有人用再决定。

## 怎么连接

### 找到它

1. 用 Windows 自带的服务发现（`DnsServiceBrowse`）找 `_home-assistant._tcp.local`。装在 Docker 里的可能只报容器内部的地址，所以每个地址都要先回应 Home Assistant 的问候才算。
2. 一个都没有回应，就试 `homeassistant.local:8123`。
3. 再不行就填地址。Docker 桥接网络或别的 VLAN 里的 Home Assistant 要这样。

自己开 UDP 端口发 mDNS 的做法不要用：同一台电脑上，它三种发法都没收到回答，Windows 的接口有。原因没有查。

### 登录

| 方式 | 使用者要做的 | 建议 |
| --- | --- | --- |
| 浏览器登录（OAuth 2） | 点「登录」，在自己的 Home Assistant 页面登录 | **主要方式** |
| 长期访问令牌 | 到个人资料页建一个，复制，贴进来 | 备用 |

- 官方文档要求应用有自己的网站作 `client_id`。但源码里，`client_id` 与 `redirect_uri` 的协议、主机和端口相同就通过，而且接受 `http://127.0.0.1:<端口>/`。所以插件在本机临时开一个端口接回调即可，不用架网站。2024.4.0、2026.6.0、2026.11.1、2026.12.0 的源码都是这样。
- 换新令牌时要用登录时的同一个 `client_id`，所以端口要一起记住。
- 加上 `state` 和 PKCE（S256）。旧版本不认识 PKCE，要确认它会忽略。
- 登录得到的权限和那个使用者一样，Home Assistant 没有只给部分设备的令牌。要在面板里写明；想限制的人可以另建一个非管理员账户。
- 登录信息按 Windows 账户加密，放在插件自己的文件夹里：小面板和大窗口是两个进程，`Save` 只有面板能用。「退出登录」要通知 Home Assistant 作废（`/auth/token`，`action=revoke`），不能只删本机的。

### 用到的命令

| 命令 | 用途 |
| --- | --- |
| `subscribe_entities` | 先给全部状态，之后只给变化 |
| `config/entity_registry/list_for_display` | 名称、区域、是否隐藏、是否诊断项 |
| `config/area_registry/list`、`config/device_registry/list` | 区域名称；设备自己没设区域时，用它所属装置的 |
| `call_service` | 执行 |
| `conversation/process` | Assist |

- 这些读取命令都不要求管理员。最低版本建议定 2024.4，Raycast 的同类扩展也是这个版本；实体和装置列表在 2024.4.0 的源码里已确认。
- `subscribe_entities` 的按类别筛选只在较新的版本有，2024.4.0 没有。要兼容就传 `entity_ids`，或者全收再自己筛。
- 执行后不要自己假设成功，等状态变化再更新画面，和 Roon 插件调音量的做法一样。

### HTTPS

宿主的 `Http` 请求只接受没写端口的 `https` 域名，局域网的 `http://…:8123` 用不了，所以连接由插件自己开。

- 局域网 `http`：标准库就够。
- 外网 `https`（Nabu Casa 或自己的域名）：用 LocalSend 插件已经在用的 `rustls`，证书交给 Windows 验证，自己写一小段调用 `CertGetCertificateChain`。
- 不能直接用 `rustls-platform-verifier`：0.6 和 0.7 都会带进 `webpki-root-certs`（CDLA-Permissive-2.0），不在 `deny.toml` 的允许清单里。Windows 上用不到它，但 `cargo deny` 检查所有平台。
- `http` 只允许连局域网地址。令牌在明文连接里谁都看得到，不能这样走外网。
- 自签证书第一版不支持，直接说明原因。

## 面板的限制

| 限制 | 影响 |
| --- | --- |
| 列表的一行只能放文字和至多 4 个按钮，没有开关和滑块 | 小面板里亮度、温度要点进设备才能调；大窗口没有这个限制 |
| 一个列表至多 1,000 行 | 要筛选；隐藏和诊断类实体默认不列 |
| 一个面板至多 64 张图 | 图标按类别做，不按设备做 |

关键字 `ha`、`homeassistant`、`智能家居` 和现有插件不冲突。

## 同类产品

| 产品 | 做法 |
| --- | --- |
| [Raycast 扩展](https://www.raycast.com/tonka3000/homeassistant)（约 3.3 万次安装） | 按类别分成很多条命令，含 Assist |
| [PowerToys 命令面板扩展](https://microsoft.github.io/CmdPal-Extensions/extensions/nickknissen.home-assistant-command-palette/) | 和我们最接近；要自己建长期访问令牌 |
| [HASS.Agent](https://github.com/hass-agent/HASS.Agent) | 常驻后台，重点是通知、电脑传感器和远程命令 |

可以比它们好的地方：浏览器登录，以及一个关键字直接搜全部设备，不用先选类别。

## 验证到哪里

| | |
| --- | --- |
| 实测（Home Assistant 2026.11.1，没有登录） | WebSocket 握手并收到 `auth_required`；用 `127.0.0.1` 的 `client_id` 能开始登录流程；支持 PKCE；Windows 服务发现有回应；`homeassistant.local` 能解析 |
| 用测试里的 Home Assistant | 登录（有和没有 PKCE）、令牌、状态、区域、执行、拒绝、断线重连、Assist、小面板、大窗口 |
| 实测（同一台，登录后只读） | 浏览器登录并跳回；752 个实体、9 个区域，不到 0.1 秒就绪；搜索不分简繁 |
| 用户自己试过 | 在真的家里使用，没有问题 |
| 还没测 | Nabu Casa、上千个实体的家 |

## 来源

- 官方文档：[WebSocket API](https://developers.home-assistant.io/docs/api/websocket/)、[Authentication API](https://developers.home-assistant.io/docs/auth_api/)、[Conversation API](https://developers.home-assistant.io/docs/intent_conversation_api/)
- 源码（[home-assistant/core](https://github.com/home-assistant/core)，Apache-2.0）：`components/auth/indieauth.py`、`components/auth/login_flow.py`、`components/websocket_api/commands.py`、`components/config/*_registry.py`、`components/zeroconf/__init__.py`
