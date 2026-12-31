# 复古游戏

在面板里玩你自己的 GBA、GB、GBC 游戏；装了 EmuDeck 的话，其他主机的游戏也在同一面墙上，用它装好的模拟器打开。在输入框打 `游戏` 或 `复古`（也可以用 `game`、`retro`、`gba`）打开，回车就从上次停下的地方继续。

它不带任何游戏，也不提供下载。请用你自己的游戏文件。

## 游戏库

- **把游戏拖进来**，或在「···」里选「添加游戏…」「添加文件夹…」。支持 `.gba`、`.agb`、`.gb`、`.gbc`、`.cgb`、`.sgb`、`.dmg`，以及装着它们的 `.zip`。
- **还没有放游戏的文件夹**：第一页的「建一个文件夹」会在「文档」里建好 `复古游戏`，里面分 `gba`、`gb`、`gbc`，然后打开它，把游戏放进去就行。不按就不会建。
- **管理文件夹**：「管理中心 › 我的扩展 › 复古游戏」里列出正在读的每个文件夹，可以添加、打开、不再读取。不再读取只是从游戏库拿掉，文件、存档和进度都留着。
- **装了 EmuDeck** 的话，它的 `roms\gba`、`roms\gb`、`roms\gbc` 会自动读进来，不用设置，装在哪个磁盘都行。其他主机见下面。
- **照片墙**：15 个游戏以上，往哪边拖都没有尽头；少于 15 个时每个只出现一次。同一个游戏再次出现时，显示的是你玩过的另一个画面。
- **缩放**：鼠标滚轮，或触控板双指张合；放到最大后再滚一格就进入中间那个游戏。`Esc` 回到原来的大小。触控板双指滑动是移动。
- **找游戏**：直接打名字，或打主机名，例如 `psp`、`playstation`。

封面是插件自己把游戏跑几十秒，从里面挑一张最热闹的画面。不满意时，在暂停里按「设为封面」。

## 玩

| | 键盘 | Xbox 手柄 |
| --- | --- | --- |
| 方向 | 方向键 | 十字键或左摇杆 |
| A、B | `X`、`Z` | A、B |
| 左右肩键 | `Q`、`W` | LB、RB |
| 开始、选择 | `Enter`、右 `Shift` | 菜单、视图 |
| 按住快进（4 倍） | `Tab` | RT |
| 暂停 | `Esc` | LT |

键盘和手柄都可以改：暂停里的「按键」，点哪个就换哪个。

**切到别的程序，或面板收起来，游戏就自己暂停。**

游戏外面是一台掌机，按着的键会亮。画的那台还有一盏灯，绿色是在玩、橙色是暂停。在暂停里按「外壳」可以换，选了就记住：

| 外壳 | 画面占面板的高度 |
| --- | --- |
| 画的掌机：自己画的，没有照着哪台真机 | GBA 82%，GB、GBC 90% |
| 真机样子：照着当年卖的样子画的，GB 那台的按键在画面外，不会亮 | GBA 64%，GB、GBC 84% |
| 不要外壳 | 100% |

其他主机的模拟器在自己的窗口里，没有这个外壳。

暂停之后：

- **往回看**：最近一分钟，每秒一格。拖到哪里，就从哪里继续。
- **存下这里**：把那一刻存下来，每个游戏最多 12 个，满了就换掉最旧的。
- **从头开始**：先把原来的进度存成一个存档，再重新开机。不开始玩也能选，在游戏库的「···」里。

## 其他主机的游戏（EmuDeck）

不用设置，装好就会自动接上：

1. 装 [EmuDeck](https://www.emudeck.com/)，哪个磁盘都行，网络硬盘也可以。
2. 在 EmuDeck 的「Manage Emulators」里装要用的模拟器。
3. 把游戏放进 `Emulation\roms` 里对应主机的文件夹，比如 PSP 的放 `roms\psp`。

游戏库右下角的「主机」会一步一步告诉你还差什么，装好一步自己就往下走；还没有游戏时，从第一页的「添加 PSP、PS2 等其他主机的游戏」进去。接上以后，那一页把游戏按主机分开放，点一台就只看它的游戏。

**不用装 ES-DE**：有哪些主机、哪种文件是游戏、用哪个模拟器，插件自己带着 ES-DE 的列表。没有它时，游戏名就是文件名，也没有封面。

**装了 ES-DE**（EmuDeck 里的 EmulationStation-DE）就照它的来：游戏名、封面、用哪个模拟器，你在里面加的主机也算。

- 按「打开」后，游戏在模拟器自己的窗口里玩，不在面板里。所以没有暂停、往回看和「存下这里」，存档由模拟器自己管。
- 有 EmuDeck 的启动脚本时一定经过它，云存档才会先下载、玩的时候再上传。第一次等得久一点是正常的。
- 用哪个模拟器：装了 ES-DE 时先看 ES-DE 里给这个游戏选的，再看给这台主机选的，再用默认的。选中的没有装，就用列表里下一个装了的。
- 封面依次找 ES-DE 的 `covers`、`box2dfront`、`screenshots`、`titlescreens`、`miximages`、`3dboxes`、`fanart`，都没有就只写名字。在 ES-DE 里换了封面，下次打开就跟着换。
- ES-DE 里隐藏的游戏不显示。多张光盘的游戏有 `.m3u` 时只显示一个，`.cue` 用到的 `.bin` 不单独显示。
- 只读，不写：ES-DE 的列表、设置、游戏文件都不改。设置文件里可能有账号密码，只取游戏、封面和启动脚本在哪里的那几行。

## 存档

- 游戏自己的存档（在游戏里选「保存」的那种）每秒检查一次，有变化就写下来。写的时候先写新文件再换过去，中途断电也不会坏掉原来的。
- 每次开始玩，会先把上一次的存档另存一份 `game-before.sav`。
- 第一次玩时，如果游戏文件旁边有同名的 `.sav`（别的模拟器留下的），会拿来用。那个文件只读，不改。
- 存档读不出来时不会开始，免得用空的盖掉。
- 都在插件自己的文件夹里，不联网。

## 还没做的

- 把 ES-DE 放进面板里当游戏库。
- 不是 EmuDeck 装的 ES-DE。
- GBA、GB、GBC 和 EmuDeck、RetroArch 共用存档。
- 联机、金手指、体感和震动卡带。
- `.7z` 压缩包。

## 用到的

模拟器核心是 [mGBA](https://mgba.io) 0.11.0，用 [MPL-2.0](LICENSE-mGBA) 授权，原样放在 [`crates/mgba-core`](../../crates/mgba-core/)。没有放任何主机的 BIOS，用的是 mGBA 自己写的替代。

「真机样子」的两张图是 mezzb 画的，来自 [libretro/common-overlays](https://github.com/libretro/common-overlays)，用 [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) 授权，显示时裁剪、缩小过，按着的键加了颜色。原文件和说明在 [`src/view/shells`](src/view/shells/)。

主机和模拟器的列表来自 [ES-DE](https://gitlab.com/es-de/emulationstation-de) 3.4.1，用 [MIT](LICENSE-ES-DE) 授权，原样放在 [`src/esde`](src/esde/)。

商店截图里的游戏都是作者允许展示的自制游戏，不在这个仓库里：

- [Skyland](https://github.com/evanbowman/skyland-gba)，Evan Bowman，MPL-2.0。
- [Tobu Tobu Girl](https://github.com/SimonLarsen/tobutobugirl) 和 [Tobu Tobu Girl Deluxe](https://github.com/SimonLarsen/tobutobugirl-dx)，Tangram Games，画面用 [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) 授权。
- [Shock Lobster](https://github.com/tbsp/shock-lobster)，Dave VanEe，zlib。
- [Libbet and the Magic Floor](https://github.com/pinobatch/libbet)，Damian Yerrick，zlib。

其他主机的封面是画出来的，没有这些游戏。做法在 [`tools/shots/retro.py`](../../tools/shots/retro.py)。
