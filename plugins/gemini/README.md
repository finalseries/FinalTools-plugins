# 问 AI

打一句话，直接在面板里看 Claude、ChatGPT 或 Grok 的回答，用你在自己电脑上已经登录的账号，不用密钥。也可以发到 Gemini、Claude、ChatGPT 或 Grok 的应用或网页。

在输入框打问号，接着打问题，例如 `? 天空为什么是蓝的`。中文输入法的 `？` 也行，不用切换。打 `ai`、`ask` 或 `问` 开头也一样。先打好字再按 Ctrl+Enter 也会交给它。

**翻译刚复制的外文：** 复制一句外文，呼出 FinalTools，第一行是「用 问 AI 翻译」。在这一行按 Enter 就马上发给「打开时先问」的那一家，不用再按一次；不按就什么都不发。一个英文词、中文、看起来像代码的不会出现这一行。需要比 0.18.0 更新的 FinalTools，旧版没有这一行。

## 怎么用

带着问题打开面板时**不会马上发送**（上面的翻译除外）。先看一眼中间：问谁，用哪个模型；对了就按 Enter。整个窗口的颜色就是现在问的那一家，换一家时颜色从那一边扫过来。

| 想做什么 | 按什么 |
| --- | --- |
| 换一家 | ← →（光标在文字末尾时），或 Ctrl+1 到 Ctrl+4 |
| 换模型 | 点名字旁边的模型，或 Ctrl+J 换下一个 |
| 追问 | 按 Enter 之后输入框会清空，接着打要追问的 |
| 同一句话换个模型再问 | 换好模型，输入框空着按 Enter |
| 没得到回答，重新问 | 输入框空着按 Enter |
| 指着屏幕上的东西问 | Ctrl+G，见[下面](#指着屏幕问) |
| 换行 | Shift+Enter |
| 停止 | Ctrl+D，已经写出来的会留着 |
| 复制最新的回答 | Ctrl+Shift+C |
| 看之前的对话、接着问 | 点左边那一段，或按 ↓ 选到它再按 Enter |
| 开始新对话 | Ctrl+N，或点左边第一行 |
| 删除现在这段对话 | Ctrl+Shift+D |
| 拿到它的应用或网页里问 | Ctrl+E，只有这一次 |
| 设置 | Ctrl+S |

**长的问题**：输入框会跟着变高，最多 6 行，再多就在里面滚动。贴上的文字保留换行；有 10 行或 1000 个字以上的，收成输入框下面的一张小卡片「粘贴的文字」，点一下放回输入框里看和改，按 × 拿掉，后面照样可以接着打问题。

想省掉那一次 Enter，在[设置](#设置)里打开「带着问题打开时马上提问」。

**打开时先问谁**：默认是「自动」，看你订阅了哪一家，按 Gemini、Claude、ChatGPT、Grok 的顺序选第一个有订阅的；有 Gemini 订阅时用 Neon。一家都没有时，先选填了密钥的，再选电脑上装了程序的。想固定某一家和它的模型，或者打开时接着用上次的，在[设置](#设置)里的「先问」改；查到的订阅也写在那里。临时换一家或换模型不会改掉这个设置，其他各家的模型分别记住。

订阅每天查一次：Claude、ChatGPT、Grok 问它们各自的命令行程序，Gemini 看开着的桌面版账号按钮上写的方案（没开着就看不到，下次再看）。只留下方案的名字，不提问，也不用额度。

**各家的对话是分开的**：一家的问答不会送给另一家。之前的对话一直列在左边，按今天、昨天、更早分开，最多 100 段（全部文字合计约 1 MB，超过时先忘掉最旧的）。换到别的对话时，正在写的回答会继续写完，左边那一行后面有一个点；同一时间最多等 3 段这样的，再多就停下来，留住已经写出来的。没得到回答的问题也留在左边，点开它按 Enter 就再问一次。不想留的可以逐段删除，也可以在[设置](#设置)里关掉「记住最近的对话」，关掉就全部删除。

这个画面要用比 0.11.0 新的 FinalTools；旧版也能用，只是没有颜色和大标志，列表和回答换成一般的排法，输入框只有一行，也不会自己清空。

## 指着屏幕问

看不懂某个按钮、报错或图表时，不用先截图再说明是哪里：

1. 打开 问 AI，按 **Ctrl+G**。FinalTools 收起来，屏幕变暗、停在这一刻。
2. 指针移到哪里，那个按钮、输入框或段落就亮起来。**点一下**选中它；**拖动**框出任意一块；**滚轮**换成更大或更小的一层。Esc 或右键取消。
3. 面板回来，里面是选中的画面和从那里读到的文字。看过之后打问题，按 Enter 才发送；不打字直接按 Enter，就问「这是什么？」。

- 点选时，画面里用红框标出选中的东西，并带上它旁边的一点内容，让 AI 知道它在哪里；同一个窗口以外的不带。拖动框出来的，只有框里的那一块。
- 亮起来的框和读到的文字来自 Windows 的无障碍接口，和读屏软件用的一样。程序没有提供的（一些游戏、自己画界面的程序、以管理员身份运行的程序）只能选到整个窗口，这时用拖动框。
- **密码框里的内容不读。** 画面仍然是屏幕上看到的样子，选之前先看一眼里面有没有不想给别人看的。
- 读到的文字最多 2000 字，可以在面板里看全部、选择不发；整个画面也可以拿掉（Ctrl+Shift+G）。按 Enter 之前什么都不发。
- 画面只跟着那一个问题，接着追问时那一家还记得它。画面和读到的文字**不存进对话记录**，以后再打开那段对话，只会写着当时问的是屏幕上的一处。
- 只有在面板里回答的才看得到画面：命令行程序，或 API 密钥。选着应用或网页时，会自动换到在面板里回答的那一家；一家都没有的话，面板会说明。
- 想少按一次：在「管理中心 › 我的扩展」里给 问 AI 设一个自己的快捷键，按它打开面板，再按 Ctrl+G。

## 设置

「管理中心 › 我的扩展 › 问 AI」：打开时先问谁、每一家在哪里回答和它的密钥、要不要记住对话。需要比 0.17.0 更新的 FinalTools；更早的版本没有这一页，设置在面板里（Ctrl+S），内容一样。临时换一家、换模型一直都在面板里。

## 三种回答方式

每一家分别记住，在[设置](#设置)的「在哪里回答」里选。没选过的话，电脑上有那一家的命令行程序就用它，没有就去应用或网页。

| | 命令行程序 | 应用或网页 | API 密钥 |
| --- | --- | --- | --- |
| 回答在哪里 | 面板里，边写边显示 | 那一家的新对话里 | 面板里，写完一次显示 |
| 用什么账号 | 你在那个程序里登录的 | 你在那里登录的 | 你的密钥，按 API 的价格算，**和订阅是分开的** |
| 上网搜索 | 会，需要时自己搜 | 看那一家 | 不会 |
| 哪几家有 | Claude、ChatGPT、Grok | 都有 | 都有 |

### 命令行程序

| | 程序 | 登录一次 |
| --- | --- | --- |
| Claude | [Claude Code](https://code.claude.com/docs/en/setup) | 在终端运行 `claude` |
| ChatGPT | [Codex](https://learn.chatgpt.com/docs/codex/cli) | 在终端运行 `codex` |
| Grok | [Grok CLI](https://docs.grok.com/build/overview) | 在终端运行 `grok` |

- 插件运行的是你装的、没有改过的程序，登录是那个程序自己的事；插件不读取它的登录信息。用量算在你的订阅里，和你在那个程序里用是一样的。
- 面板一打开就先把程序启动好，这时不会问任何问题，也不用额度。所以按 Enter 之后，通常一两秒就开始出字。关掉面板程序就结束，没写完的回答留下已经写出来的部分，还没开始回答的留下问题。
- 默认让它想得少、答得快；[设置](#设置)里可以打开「多想一会儿再回答」。
- **只让它上网搜索。** 读写文件和运行命令的工具都关掉了，你自己设的 hooks 和 MCP 服务器也不带进来；问题里的 `@文件` 和 `/命令` 只当成普通的字。例外是 Grok CLI：它没有办法不带上你在 `~/.grok/config.toml` 里接的 MCP 服务器和 hooks。它要用那些工具时要先问，插件一律拒绝；你在 Grok 里设成总是允许的，插件看到它在用就马上停止，但那一次可能已经用出去了。
- Claude Code 和 Codex 不留这些对话的记录；Grok CLI 会照它平常的做法记在 `~/.grok/sessions`。
- Gemini 没有这种方式：Google 的命令行程序是 Antigravity，会用掉你在那里工作用的额度。

各家对这种用法的说法不一样，用之前自己看一下：[OpenAI](https://learn.chatgpt.com/docs/app-server) 和 [xAI](https://docs.grok.com/build/overview) 的文档都有给别的程序用的接口；[Anthropic](https://code.claude.com/docs/en/legal-and-compliance) 写明不允许第三方开发者替用户用订阅的凭证发请求，同时说不妨碍用户自己登录没有改过的 Claude Code。这里属于后一种还是前一种，它没有明说。不放心的话，在[设置](#设置)里把 Claude 改成应用或 API 密钥。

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

- 模型选「沿用上次的」就用 Gemini 里当时选着的，插件不改它；选 Helium、Neon 或 Carbon，插件会先在 Gemini 里换好再发送。换不成就不发送。换了之后，Gemini 里也会停在那个模型。
- Gemini 的输入框里有你没发出去的字时，插件不动它，面板会说明。
- 哪一步没成功就停在那一步，面板写明原因，问题还在输入框里，可以再试、改用网页，或换一家。看不出有没有发出去时，插件不会自己再发一次。
- Gemini 改版后可能会失效，要等插件更新。试过的版本是 1.29.3。

### API 密钥

- 追问时，之前的问答会一起送出去，所以对话越长，每次用的 token 越多。可以同时等几家，换回去就看得到。
- 可选的模型（价格是各家 2026 年 12 月的，每百万 token，以它们的账单为准）：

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
- 回答不会联网搜索，不能附文件；图片只有[指着屏幕问](#指着屏幕问)的那一种。最近 6 张会跟着每次追问一起送出去，更早的不再送。回答写完才一次显示，最多等 5 分钟；停止（Ctrl+D）只是不再等，那一家可能仍会算用量。

## 要知道的事

- 问题和选中的画面只发给你选的那一家。用 API 时，插件要求 Google、OpenAI 和 xAI 不保存对话（`store: false`；Anthropic 的接口本来就不保存对话），但它们可能为了防止滥用另外留存一段时间，以各家的条款为准。
- **用 Gemini 的免费额度时，Google 会用你的问题和回答改进它的产品**，付费的不会。Anthropic、OpenAI 和 xAI 都写明默认不用 API 的内容训练模型。
- 密钥和记住的对话由 FinalTools 加密（Windows DPAPI，绑定你的 Windows 账户）存在这台电脑，移除插件时一并删除。加密挡不住以你的账户运行的其他程序，别的插件也算在内。
- 插件自己只在用 API 时联网，而且只连你选的那一家：`generativelanguage.googleapis.com`、`api.anthropic.com`、`api.openai.com`、`api.x.ai`。
- 从旧版更新后，原来的密钥和模型都在；用密钥回答的照旧，用应用或网页的，电脑上有那一家的命令行程序时改由它在面板里回答，可以在[设置](#设置)里改回去。插件的 id 仍是 `gemini`，所以在 FinalTools 里打 `gemini` 也找得到它，但问题一样是去[设置](#设置)里「先问」的那一家。
- 本插件不是 Google、Anthropic、OpenAI 或 xAI 的产品。四家的标志是它们各自的商标，图取自 [Lobe Icons](https://github.com/lobehub/lobe-icons)，见 `LICENSE-lobe-icons`。

## 开发

```sh
cargo test -p gemini --lib                                    # 逻辑测试；Gemini 开着时会读一次它的页面，不改动
cargo test -p gemini --test host -- --nocapture               # 用 FinalTools 自己的宿主跑发行版程序，不问任何问题
cargo test -p gemini --test host -- --ignored --nocapture a_question   # 真的往本机的 Gemini 发一个测试问题
cargo test -p gemini --test host -- --ignored --nocapture a_program    # 真的问本机已登录的命令行程序，会用一点额度；FT_ASK_WHO=claude 只问一家
cargo test -p gemini --lib -- --ignored --nocapture the_programs       # 直接问那些程序，看它们说有哪些工具
cargo test -p gemini --lib -- --ignored --nocapture the_programs_say   # 问那些程序是什么方案，不提问；the_app_says 看开着的 Gemini
cargo test -p gemini --lib -- --ignored --nocapture a_model            # 在开着的 Gemini 里打开模型列表，选回原来那个
```

| 要加一家 | 改哪里 |
| --- | --- |
| 名字、模型、价格、密钥 | `src/who.rs` |
| 应用或网页怎么打开 | `src/route.rs` |
| 命令行程序怎么启动、怎么说话 | `src/cli/` 里它自己的文件 |
| API 怎么问、怎么答、怎么报错 | `src/api/` 里它自己的文件 |
| 记住的设置 | `src/panel/kept.rs` |

`src/cli.rs` 启动命令行程序、收它说的话，`src/app.rs` 是往 Gemini 桌面版发送的步骤和什么时候停手，`src/win.rs` 是 UI Automation、剪贴板和打开网址，进程的 Job，全部 `unsafe` 代码都在这个文件里；`src/answer.rs` 把回答排成面板能显示的样子，`src/panel.rs` 是面板的状态，`src/panel/view.rs` 是它显示什么，`src/panel/looks.rs` 是每一家的标志和颜色。

Gemini 改版后先看 `win.rs` 的 `look_at`：输入框认的是 `ql-editor`（空的时候有 `ql-blank`），「新对话」认的是 `side-nav-sparkle-button` 或指向 `gemini.google.com` 首页的链接，模型列表认的是 `input-area-switch` 按钮，它的名称里有现在的模型，展开后是一组单选钮；发送按钮是写进字之后多出来的按钮里，名称就是「发送」的那一个（各种语言的完整名称列在 `app.rs` 的 `SEND`；它的 class 和别的按钮一样，认不出来）。
