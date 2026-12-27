# 键盘、鼠标、手柄快速检测：可行性研究（2026-12-25）

状态：0.1.0 照这份研究做了，在 [`plugins/input-check`](../plugins/input-check/)。和研究时想的不同的地方，写在最后的「做的时候改了什么」。0.2.0 改放在面板里，见「0.2.0：搬进面板」；下面说到「自己的窗口」的地方，是 0.1.0 的样子。

## 结论

能做，用到的库仓库里都已经有。做一个有自己窗口的插件（`"panel": false`，和文件编辑器一样），用 GPUI 画：

| 设备 | 用什么读 | 能测出 |
| --- | --- | --- |
| 键盘 | Raw Input，加上窗口在最前面时才装的低级键盘钩子 | 每个键有没有反应、连击（按一次出两次）、同时能按几个键、卡住不放的键 |
| 鼠标 | Raw Input | 左右中键和侧键、滚轮方向与倒滚、连击、回报率 |
| Xbox 类手柄 | XInput | 所有按键、两个扳机、摇杆漂移与圆度、电量、震动 |
| 其他手柄 | Raw Input 的 HID 报告 | 按键与摇杆，先显示编号；PS4、PS5、Switch 的按键名称放第二版 |

不用面板，是因为面板收不到完整的按键：FinalTools 的输入窗口先拿走每个键，`Esc` 关面板，方向键、`Tab`、`Enter` 用来移动和确认（FinalTools 仓库 `docs/08-plugins/panel.md` 第 3 节），打的字还会进输入框。

## 怎么算「快速」

- 打 `手柄` 或 `键鼠` 按 `Enter` 就开窗口，没有向导，也不用先选设备：**碰哪个设备，画面就切到哪个**。
- 每项直接给一句结论：「正常」「注意」「还没测」。没按过的键只算「还没测」，不算坏。
- `Esc` 也是要测的键，所以不能按一下就关窗口；用窗口的关闭按钮，或按住 `Esc` 两秒。

## 本机实测

Windows 11 26300，手柄是 `3537:1093`（以 Xbox 360 模式连接）。小样是一次性的，没有放进仓库。

| 问题 | 结果 |
| --- | --- |
| XInput 读得到吗 | 读得到，每次调用 1.3 微秒。1 毫秒定时器每秒读 763 次，占一个核心的 0.52% |
| 手柄回报率 | 包序号每秒变 1000 次 |
| 同一支手柄会不会出现两次 | 会。它也出现在 Raw Input 里，名称带 `IG_`，靠这个去重 |
| 手柄的 HID 报告够用吗 | Xbox 类不够：只有 5 个轴，两个扳机合成一个，所以必须走 XInput |
| 钩子拦下的键，Raw Input 还收得到吗 | **收不到**。不拦时两边都收到 2 个事件，拦下后 Raw Input 收到 0 个 |
| 能从 Windows 知道键盘是几键的吗 | **不能**。报的键数是 109、173、240、264，和实体对不上 |
| 能直接列出「几个键盘、几个鼠标」吗 | **不能照抄**。这支手柄自己就多报一个键盘和一个鼠标，还有软件做的虚拟键盘 |

由此定下：

- 被拦下的键（`Win`、`Alt+Tab` 等）由钩子自己记，这些键不知道来自哪个键盘。
- 键盘图固定画 104 键，图上没有的键列在旁边。
- 设备列表按 VID / PID 合并，有过输入才点亮。

钩子那一项用的是程序送出的 F24，不是实体按键，要用真键盘再确认一次。没有测：真的震动、摇杆推动时的数值、鼠标高回报率、无线与蓝牙手柄、PS 与 Switch 手柄。

## 为什么不用别的

| 方案 | 不用的理由 |
| --- | --- |
| GameInput（微软新的统一接口，4.1） | 要么在用户电脑上装 MSI，要么随包带微软编好的 `GameInputRedist.dll`（1.3 MB）和 `GameInputRawInputProxy.exe`。那不是从本仓库源码编译的，和商店的承诺冲突；许可证也是专有条款，要求最终用户同意它 |
| Windows.Gaming.Input，以及默认用它的 `gilrs` | 要有焦点才给数据：本机小样没有前台窗口，看得到手柄，读数的时间戳一直是 0。换成 `gilrs` 的 XInput 后端则只剩 Xbox 类，自己调用只是几个函数 |
| SDL3 | 手柄支持最全，但要带一整套 C 库 |
| 只用 GPUI 的键盘和鼠标事件 | 分不出是哪个设备，也算不出回报率 |

SDL 社区的手柄对照表（Zlib，Windows 有 874 条，含 PS4、PS5、Switch Pro）第二版可以取用需要的几条。`Zlib` 已在 `deny.toml` 的允许清单内。

## 要注意的

- **键盘钩子看起来像键盘记录器。** 只在窗口在最前面时安装，切走就卸下；只记每个键的次数和时间间隔，不记顺序，不存盘，不联网。README 和商店页要写明。
- **有些键测不到。** `Fn` 通常由键盘自己处理，Windows 看不到；`Ctrl+Alt+Del` 拦不住。画面要写明，不能让人以为键坏了。
- **漂移只能测到手柄送出来的值。** 本机这支静止时四个轴都是 0，可能是固件自己做了死区，所以结论写「没有测到漂移」，不写「摇杆没有问题」。
- **连击是推测，不是诊断。** 松开到再按下的间隔太短才标「注意」。门槛要用真的设备调，手快的人也会按得很快。
- **鼠标回报率要一直移动才准**，而且要在单独的线程上读，不能和画面同一个线程。
- **键盘回报率不测。** 键盘只在按下和松开时送出事件，算不出可信的数字。
- **Raw Input 每个进程每类设备只能有一个窗口接收**，所以全部由一个线程统一登记。
- 蓝牙的 PS4、PS5 手柄要震动，得切到扩展报告模式，切了之后其他用 DirectInput 的程序会读不到，直到手柄重新开机。检测工具不该有这种副作用，所以蓝牙连接时不做震动。

## 分两版做

1. **0.1.0**：键盘、鼠标、Xbox 类手柄全部项目；其他手柄能看按键编号和摇杆。
2. **以后**：PS4、PS5、Switch Pro 的按键名称与图示，USB 连接时的震动。要有实体手柄才能验收。

不做：延迟测试（没有外部仪器量不准）、改键、灯光、固件、DPI 测量（要拿尺量，不算快速）。

## 依赖

和汇率换算的窗口相同：`gpui`、`gpui_platform_windows`、`raw-window-handle`、`windows`。`image` 只用来把阴影交给 GPUI，不开任何图片格式，版本就是 GPUI 自己用的那个。`windows` 多开几个功能：`Win32_UI_Input`、`Win32_UI_Input_XboxController`、`Win32_Devices_HumanInterfaceDevice`。实测独占内存约 80–100 MB（150% 缩放，插着手柄），都是窗口本身的；窗口在最前面时占一个核心的 1–3%，切到别的窗口后不到 1%。窗口关掉就结束，不常驻。

## 做的时候改了什么

- **键盘只用钩子，不再同时登记 Raw Input。** 钩子看得到全部按键，两边都收反而要对账；代价是分不出按键来自哪个键盘，画面本来就不显示它。
- **窗口在最前面时，所有键都拦下，不只是系统快捷键。** 否则 `Tab`、`Enter`、空格会按到窗口自己的按钮。松开时先问系统：它认为这个键按着（窗口到最前面之前就按下的），就放行，不然它会以为一直按着；否则也拦下。
- **按住 `Esc` 两秒后，松开才关。** 一到两秒就关的话，还按着的 `Esc` 会重复送给下一个窗口，把别的东西也关掉。
- **程序送出的按键不算。** GPUI 把窗口叫到最前面时会自己送一次 `Alt`，不排除的话一打开就显示「左 Alt 有反应」。
- **两个时钟一起看。** 电脑忙的时候，几个事件会挤在一起才送到，光看收到的时间会误判成连击；Windows 自己的时间戳不受影响，但一格是 16 毫秒。取两者算出来较长的间隔。
- **连击的门槛是 30 毫秒**，键盘、鼠标、手柄相同。还要用真的坏掉的开关再调。
- **设备的阴影是启动后算一次的图。** GPUI 只有方框的阴影。

## 0.2.0：搬进面板

0.1.0 另开窗口，是因为面板收不到完整的按键。后来 FinalTools 能把插件自己的窗口放进面板（`"hosted": true`），缺的只剩键盘，用「锁定」补上：

- **键盘钩子早于输入框。** 锁定时钩子把每个键都留下，FinalTools 和 Windows 都收不到，所以不用改 FinalTools。插件也告诉 FinalTools 按键都归面板（`keys`）：钩子不管程序送出的按键，这样它们也不会打进输入框。
- **插件的窗口从不在最前面**，在最前面的是 FinalTools 的输入窗口。所以钩子装不装，看的是「左右边和我对齐、并把我包在里面的窗口在最前面，而且我看得见」。FinalTools 没把它放好，三秒后就解锁。
- **什么时候解锁：** 按住 `Esc` 两秒后松开、按左上角的锁、换到别的程序。最后一种每 0.1 秒看一次，但钩子每来一个键都会先看，所以换过去后打的字不会被留下。
- **解锁后留在结果页**，再按一次 `Esc` 才关面板：结果不会因为想停下来就不见。
- **打开时手柄已经按着的键不算碰过。** 手柄放在桌上被东西压着时，0.1.0 一打开就跳到手柄。

在真的 FinalTools 里走过一遍，浅色和深色都一样：`Win`、`Alt+Tab` 和打的字都没有漏出去；换程序、叫回来、关掉再打开都对。走查用的是认得程序按键的临时版本，实体键盘要再试。

## 来源

- [RAWINPUTDEVICE](https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-rawinputdevice)、[RegisterRawInputDevices](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registerrawinputdevices)：系统快捷键不受 `RIDEV_NOHOTKEYS` 影响；每类设备每个进程只有一个窗口
- [Using Raw Input](https://learn.microsoft.com/en-us/windows/win32/inputdev/using-raw-input)：高回报率设备用 `GetRawInputBuffer` 整批读
- [Disabling Shortcut Keys in Games](https://learn.microsoft.com/en-us/windows/win32/dxtecharts/disabling-shortcut-keys-in-games)：用低级钩子拦 `Win` 键，失去焦点时要停
- [XInputGetState](https://learn.microsoft.com/en-us/windows/win32/api/xinput/nf-xinput-xinputgetstate)、[XInput 与 DirectInput](https://learn.microsoft.com/en-us/windows/win32/xinput/xinput-and-directinput)：扳机分开与合并、两边都会列出同一支手柄
- [GameInput sideloading](https://learn.microsoft.com/en-us/gaming/gdk/docs/features/common/input/overviews/input-agility-redistributable?view=gdk-2610)、[Microsoft.GameInput](https://www.nuget.org/packages/Microsoft.GameInput)（包内的 `LICENSE.txt`）
- [Windows.Gaming.Input](https://learn.microsoft.com/en-us/uwp/api/windows.gaming.input)：要有焦点；[gilrs](https://docs.rs/crate/gilrs/latest)
- [SDL：PS4 震动与扩展报告](https://wiki.libsdl.org/SDL3/SDL_HINT_JOYSTICK_HIDAPI_PS4_RUMBLE)、[SDL_GameControllerDB](https://github.com/mdqinc/SDL_GameControllerDB)
