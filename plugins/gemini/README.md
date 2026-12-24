# 问 Gemini

打一句话按 Enter，就在 Gemini 桌面版开一个新对话并发送。也可以改用你自己的 Gemini API 密钥，直接在面板里看回答。

在输入框打问号，空一格，接着打问题，例如 `? 天空为什么是蓝的`，按 Enter。中文输入法的 `？` 也行，不用切换。打 `gemini` 或 `gm` 开头也一样。问号后面的空格不能省。

## 两种去处

在面板最上面选，会记住：

| | Gemini 应用（默认） | 在这里回答（API 密钥） |
| --- | --- | --- |
| 回答在哪里 | Gemini 桌面版的一个新对话里，也留在你的 Gemini 历史记录 | 面板里，可以接着追问；关掉面板就没了 |
| 用什么 | 你在 Gemini 桌面版登录的账号，算 Gemini 应用的用量 | 你自己的 API 密钥，按 API 的免费额度或价格算 |
| 需要什么 | 装好并登录 [Gemini 桌面版](https://gemini.google/desktop/) | 在 [aistudio.google.com/apikey](https://aistudio.google.com/apikey) 建立密钥 |

两种都不经过 Antigravity。

### Gemini 应用

- 新对话用的是 Gemini 里当时选着的模型和模式，插件不改它。
- **没装桌面版时**，按 Enter 会复制问题并打开网页版，到那里按 Ctrl+V 贴上，再按 Enter。Gemini 没有能直接带问题的网址。
- **Gemini 的输入框里有你没发出去的字时**，插件不动它，面板会说明。
- **哪一步没成功就停在那一步**，面板写明原因，问题还在输入框里，可以再试，或改用网页版。看不出有没有发出去时，插件不会自己再发一次。
- Gemini 没有给别的程序用的接口。插件用 Windows 的无障碍接口（UI Automation，和读屏软件一样）点「新对话」、写进问题、按发送，不模拟键盘，也不动剪贴板。Gemini 改版后可能会失效，要等插件更新。试过的版本是 1.29.3。

### 在这里回答

- 问题在输入框里改好再按 Enter 就是追问，之前的问答会一起送出去，所以对话越长，每次用的 token 越多。「清空，开始新对话」从头来过。
- 可选的模型（价格是 Google 2026 年 12 月的，每百万 token，以 Google 的账单为准）：

| 模型 | 免费额度 | 输入 / 输出 |
| --- | --- | --- |
| Gemini Helium（`gemini-helium`，默认） | 有 | US$1.50 / 7.50 |
| Gemini 3.5 Flash-Lite（`gemini-3.5-flash-lite`） | 有 | US$0.30 / 2.50 |
| Gemini Neon（`gemini-4-neon`） | 没有，要先开通付费 | US$3 / 15 |

- 回答不会联网搜索，不能附图片和文件。回答写完才一次显示，最多等 5 分钟；按「不等了」只是不再等，Google 那边可能仍会算用量。

## 要知道的事

- 问题会发给 Google。用 API 时插件要求 Google 不保存对话（`store: false`）；但**用免费额度时，Google 会用你的问题和回答改进它的产品**，付费的不会。
- 密钥由 FinalTools 加密（Windows DPAPI，绑定你的 Windows 账户）存在这台电脑，移除插件时一并删除。加密挡不住以你的账户运行的其他程序，别的插件也算在内。
- 插件只连 `generativelanguage.googleapis.com`，而且只在用 API 时。
- 本插件不是 Google 的产品。

## 开发

```sh
cargo test -p gemini --lib                                    # 逻辑测试；Gemini 开着时会读一次它的页面，不改动
cargo test -p gemini --test host -- --nocapture               # 用 FinalTools 自己的宿主跑发行版程序，不连网，不碰 Gemini
cargo test -p gemini --test host -- --ignored --nocapture     # 真的往本机的 Gemini 发一个测试问题
```

`src/app.rs` 是发送的步骤和什么时候停手，`src/win.rs` 是 UI Automation、剪贴板和打开网址，全部 `unsafe` 代码都在这个文件里；`src/api.rs` 是 Google 的接口，`src/answer.rs` 把回答排成面板能显示的样子，`src/panel.rs` 是面板。

Gemini 改版后先看 `win.rs` 的 `look_at`：输入框认的是 `ql-editor`（空的时候有 `ql-blank`），「新对话」认的是 `side-nav-sparkle-button` 或指向 `gemini.google.com` 首页的链接，发送按钮是写进字之后多出来的按钮里，名称就是「发送」的那一个（各种语言的完整名称列在 `app.rs` 的 `SEND`；它的 class 和别的按钮一样，认不出来）。
