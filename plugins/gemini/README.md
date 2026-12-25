# 问 AI

打一句话按 Enter，发给 Gemini、Claude、ChatGPT 或 Grok 的新对话。也可以改用你自己的 API 密钥，直接在面板里看回答。

在输入框打问号，接着打问题，例如 `? 天空为什么是蓝的`。中文输入法的 `？` 也行，不用切换。打 `ai`、`ask` 或 `问` 开头也一样。先打好字再按 Ctrl+Enter 也会交给它。

带着问题打开面板时**不会马上发送**：面板上写着会问谁、按 Enter 会怎样，要换就先换，再按一次 Enter 才发出去。

问题会去你**上次用的那一家**；想固定的话，在设置（Ctrl+S）里打开「每次打开都先问 …」。打完字直接按 ← → 换一家（光标在文字中间时，← → 是移动光标；要进去改字，按 Home 或 Ctrl+←）。Ctrl+J 也能换，旧版的 FinalTools 只能用它；没有「claude」「gpt」这样的关键字，因为插件不知道自己是被哪个关键字叫出来的，会问错人。

## 两种问法

每一家分别记住，按 Ctrl+E 切换，也可以在设置（Ctrl+S）里选：

| | 应用或网页（默认） | 在这里回答（API 密钥） |
| --- | --- | --- |
| 回答在哪里 | 那一家的新对话里，也留在你在那里的历史记录 | 面板里，可以接着追问；关掉面板就没了 |
| 用什么 | 你在那里登录的账号和用量 | 你自己的 API 密钥，按 API 的价格算。**和网页版的订阅是分开的** |
| 需要什么 | 在那里登录过 | 到那一家建立密钥 |

### 应用或网页

按 Enter 会发生什么，按之前就写在面板上：

| | 按 Enter 之后 |
| --- | --- |
| Gemini，装了[桌面版](https://gemini.google/desktop/) | 开新对话并**直接发送** |
| Gemini，没装桌面版 | 复制问题并打开网页，在那里按 Ctrl+V 再按 Enter。它没有能带问题的网址 |
| Claude，装了桌面版 | 用[官方的链接](https://support.claude.com/en/articles/14729294-open-claude-desktop-with-a-link)开新对话并填好问题，**在那里再按一次 Enter 才会发送** |
| Claude（没装桌面版）、ChatGPT、Grok | 打开网页并填好问题。会不会自动发送由网站决定；没有的话，在那里再按一次 Enter |
| 问题太长，链接带不下 | 复制问题并打开那一家，在那里按 Ctrl+V 再按 Enter。网页大约是 900 个汉字，Claude 桌面版大约是 3300 个 |

ChatGPT 和 Grok 的 `?q=` 网址不是它们写明的功能，可能会变。

Gemini 桌面版没有给别的程序用的接口。插件用 Windows 的无障碍接口（UI Automation，和读屏软件一样）点「新对话」、写进问题、按发送，不模拟键盘，也不动剪贴板：

- 新对话用的是 Gemini 里当时选着的模型和模式，插件不改它。
- Gemini 的输入框里有你没发出去的字时，插件不动它，面板会说明。
- 哪一步没成功就停在那一步，面板写明原因，问题还在输入框里，可以再试、改用网页，或换一家。看不出有没有发出去时，插件不会自己再发一次。
- Gemini 改版后可能会失效，要等插件更新。试过的版本是 1.29.3。

### 在这里回答

- 问题在输入框里改好再按 Enter 就是追问，之前的问答会一起送出去，所以对话越长，每次用的 token 越多。「清空，开始新对话」（Ctrl+N）从头来过。
- 有了回答之后按 Ctrl+J 再按 Enter，就是拿同一句话去问另一家。**各家的对话是分开的**：一家的问答不会送给另一家。可以同时等几家，换回去就看得到。
- 用哪个模型，在提问的地方就能选，追问前也可以换；每一家分别记住，选了就一直用它。可选的模型（价格是各家 2026 年 12 月的，每百万 token，以它们的账单为准）：

| 模型 | 输入 / 输出 |
| --- | --- |
| Gemini Helium（`gemini-helium`，默认） | US$1.50 / 7.50，有免费额度 |
| Gemini 3.5 Flash-Lite（`gemini-3.5-flash-lite`） | US$0.30 / 2.50，有免费额度 |
| Gemini Neon（`gemini-4-neon`） | US$3 / 15，要先开通付费 |
| Claude Opus 5.6（`claude-opus-5-6`，默认） | US$4 / 20 |
| Claude Sonnet 5.6（`claude-sonnet-5-6`） | US$2 / 10 |
| Claude Haiku 5.5（`claude-haiku-5-5`） | US$0.10 / 0.50 |
| GPT-6.2 Sol（`gpt-6.2-sol`，默认） | US$2 / 10 |
| GPT-6.3 Astra（`gpt-6.3-astra`） | US$8 / 40 |
| GPT-6 Luna（`gpt-6-luna`） | US$0.10 / 0.50 |
| Grok 4.7（`grok-4.7`，默认） | US$2 / 6 |
| Grok 4.3（`grok-4.3`） | US$1.25 / 2.50 |

- 密钥在这里建立：[Gemini](https://aistudio.google.com/apikey)、[Claude](https://platform.claude.com/settings/keys)、[OpenAI](https://platform.openai.com/api-keys)、[xAI](https://console.x.ai)。填错家的密钥不会送出去；输入框里整段是一个密钥（已经填过的；没填过的要开头认得出，并且至少 20 个字符）时，按 Enter 不会当成问题发出去。
- 回答不会联网搜索，不能附图片和文件。回答写完才一次显示，最多等 5 分钟；「不等了」（Ctrl+D）只是不再等，那一家可能仍会算用量。

## 要知道的事

- 问题只发给你选的那一家。用 API 时，插件要求 Google、OpenAI 和 xAI 不保存对话（`store: false`；Anthropic 的接口本来就不保存对话），但它们可能为了防止滥用另外留存一段时间，以各家的条款为准。
- **用 Gemini 的免费额度时，Google 会用你的问题和回答改进它的产品**，付费的不会。Anthropic、OpenAI 和 xAI 都写明默认不用 API 的内容训练模型。
- 密钥由 FinalTools 加密（Windows DPAPI，绑定你的 Windows 账户）存在这台电脑，移除插件时一并删除。加密挡不住以你的账户运行的其他程序，别的插件也算在内。
- 插件只在用 API 时联网，而且只连你选的那一家：`generativelanguage.googleapis.com`、`api.anthropic.com`、`api.openai.com`、`api.x.ai`。
- 从「问 Gemini」0.1.0 更新后，原来的密钥、模型和选择都在。插件的 id 仍是 `gemini`，所以在 FinalTools 里打 `gemini` 也找得到它，但问题一样是去上次用的（或你固定的）那一家。
- 本插件不是 Google、Anthropic、OpenAI 或 xAI 的产品。

## 开发

```sh
cargo test -p gemini --lib                                    # 逻辑测试；Gemini 开着时会读一次它的页面，不改动
cargo test -p gemini --test host -- --nocapture               # 用 FinalTools 自己的宿主跑发行版程序，不连网，不碰任何应用
cargo test -p gemini --test host -- --ignored --nocapture     # 真的往本机的 Gemini 发一个测试问题
```

| 要加一家 | 改哪里 |
| --- | --- |
| 名字、模型、价格、密钥 | `src/who.rs` |
| 应用或网页怎么打开 | `src/route.rs` |
| API 怎么问、怎么答、怎么报错 | `src/api/` 里它自己的文件 |
| 记住的设置 | `src/panel/kept.rs` |

`src/app.rs` 是往 Gemini 桌面版发送的步骤和什么时候停手，`src/win.rs` 是 UI Automation、剪贴板和打开网址，全部 `unsafe` 代码都在这个文件里；`src/answer.rs` 把回答排成面板能显示的样子，`src/panel.rs` 是面板的状态，`src/panel/view.rs` 是它显示什么。

Gemini 改版后先看 `win.rs` 的 `look_at`：输入框认的是 `ql-editor`（空的时候有 `ql-blank`），「新对话」认的是 `side-nav-sparkle-button` 或指向 `gemini.google.com` 首页的链接，发送按钮是写进字之后多出来的按钮里，名称就是「发送」的那一个（各种语言的完整名称列在 `app.rs` 的 `SEND`；它的 class 和别的按钮一样，认不出来）。
