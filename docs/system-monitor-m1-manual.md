# 系统监控 M1：人工验收清单

**安排（2026-12-28）**：这份清单延后到 M6 第一阶段总验收时一次做完。主题切换（第 1 步）与讲述人的基础读屏（第 2 步的一部分）已由项目负责人抽验，没有逐项填写；到时仍照整份清单做。

照顺序做，人要在场的约 50 分钟，其中 13 分钟是等录制、5 分钟是睡眠。第 6 步约 43 分钟，不用人看着。每步在「结果」写下通过，或看到了什么；做完后填回 [M1 验收记录](system-monitor-m1.md)。

所有命令都用 PowerShell，在工作树根目录执行。命令里的 `measure open <程序> <秒数>` 用 FinalTools 自己的宿主代码打开插件，时间到就自己关闭，也可以提前点 ×。

带 ★ 的命令需要管理员权限，写的时候没有实际执行过；画面和说明不一样时，先停下来，把输出发给我。

## 0. 准备

**0.1 编译（一般权限，已编好时约 1 分钟）。** 先保存手上的工作，关掉其他大型编译。

```powershell
$data = "$env:LOCALAPPDATA\SystemMonitor"; $mark = 'target\sm-m1-started.txt'
if (Test-Path $data) {
    Remove-Item $mark -ErrorAction SilentlyContinue
    Write-Warning "停：$data 已经存在，里面可能是你自己的设置。先不要继续，把这一行告诉我。"
} else {
    New-Item -ItemType Directory -Force target | Out-Null
    Get-Date -Format o | Set-Content $mark -ErrorAction Stop    # 收拾时用来确认数据文件夹是这次建立的
    cargo test -p system-monitor --no-run
    cargo build --release --bins -p system-monitor --target-dir target/plugins
    cargo build --release --bins -p system-monitor --features trial --target-dir target/trial-full
    $exe     = (Resolve-Path target\plugins\release\system-monitor-plugin.exe).Path
    $trial   = (Resolve-Path target\trial-full\release\system-monitor-plugin.exe).Path
    $measure = (Resolve-Path target\debug\examples\measure.exe).Path
}
```

出现「停」就不要往下做：这份清单会改动、最后还会删掉这个文件夹。

**0.2 ★ 同名 DLL（约 2 分钟）SM-EDGE-108。** 打开**以管理员身份运行**的 PowerShell，切到工作树根目录。要在第 1 步之前做：数据文件夹已经存在时，这个测试会拒绝执行。最后要看到 `1 passed`。

```powershell
cargo test -p system-monitor --test host
```

| 结果 | |
|---|---|

这个窗口先留着，第 4 步还会用到。

## 1. 系统主题（约 5 分钟）SM-REQ-140

```powershell
& $measure open $exe 600
```

| # | 动作 | 应该看到 | 结果 |
|---|---|---|---|
| 1.1 | Windows 设置 › 个性化 › 颜色，切换浅色与深色 | 2 秒内跟着变，不用重开 | |
| 1.2 | Windows 设置 › 辅助功能 › 对比度主题，依序套用四种 | 每次 2 秒内跟着变；文字、图标、Tab 的焦点框都看得清楚 | |
| 1.3 | 对比度主题设回「无」；在插件设置里固定「深色」，再把 Windows 切成浅色 | 插件维持深色 | |
| 1.4 | 再套用一种对比度主题 | 插件改用对比度主题 | |
| 1.5 | 全部改回原样，插件外观改回「跟随系统」，点 × 关闭 | 关闭时没有询问 | |

## 2. 讲述人（约 10 分钟）SM-REQ-139、114，C11 的前提

用测试版，数据放在临时文件夹，不影响真的数据。

```powershell
$t = Join-Path $env:TEMP "sm-manual-$([guid]::NewGuid())"
New-Item -ItemType Directory "$t\data" -ErrorAction Stop | Out-Null
$env:SYSTEM_MONITOR_TRIAL = $t; $env:SYSTEM_MONITOR_DATA = "$t\data"
Start-Process $measure -ArgumentList 'open', "`"$trial`"", '900' -WindowStyle Hidden
```

按 Win+Ctrl+Enter 打开讲述人，点一下插件窗口，之后只用键盘。

| # | 动作 | 应该听到 | 结果 |
|---|---|---|---|
| 2.1 | 用 Tab 走过测试、设置、隐私、关于四页的每一个控件 | 名称、类型（选项卡、单选按钮、按钮）与是否选中 | |
| 2.2 | 设置页把外观改成「深色」 | 读出新的选中状态 | |
| 2.3 | 设置页按「清除诊断记录」 | 读出确认框标题与说明，焦点在「取消」 | |
| 2.4 | 按 Esc | 焦点回到「清除诊断记录」并读出 | |
| 2.5 | 执行下面的 A，再到设置页改一次外观 | 5 秒内自动读出「设置没有保存」与原因 | |
| 2.6 | 执行下面的 B | 自动读出已保存 | |
| 2.7 | 执行下面的 C，再打开「测试」页 | 2 秒内自动读出这一页无法显示 | |
| 2.8 | 执行下面的 D，按该页的「重试」 | 页面恢复 | |

```powershell
New-Item "$t\save-fails" | Out-Null    # A
Remove-Item "$t\save-fails"            # B，然后在插件里按「重试」
New-Item "$t\page-fails" | Out-Null    # C
Remove-Item "$t\page-fails"            # D
```

再按 Win+Ctrl+Enter 关闭讲述人，点 × 关闭窗口，然后收拾：

```powershell
Remove-Item Env:SYSTEM_MONITOR_TRIAL, Env:SYSTEM_MONITOR_DATA
if ($t -like "$env:TEMP\sm-manual-*") { Remove-Item -Recurse $t }
```

表格的实听在 M3 有真的表格时做。

## 3. 资源管理器与睡眠（约 8 分钟）SM-EDGE-111、110

```powershell
& $measure open $exe 1200
```

| # | 动作 | 应该看到 | 结果 |
|---|---|---|---|
| 3.1 | 任务管理器 › Windows 资源管理器 › 重新启动 | 任务栏恢复后，插件的按钮还在；窗口可以换页 | |
| 3.2 | 让电脑睡眠，等 5 分钟后唤醒 | 5 秒内可以换页 | |
| 3.3 | 点 × 关闭 | 马上关闭，没有询问 | |

## 4. 管理员身份与连接记录，合在一起（约 18 分钟）

用 0.2 那个**以管理员身份运行**的 PowerShell，在工作树根目录。

**4.1 ★ 开始录制，先跑对照程序。** 对照程序会查一次 `example.com`，并在本机监听与连接，用来证明三种动作都录得到。

```powershell
$exe     = (Resolve-Path target\plugins\release\system-monitor-plugin.exe).Path
$measure = (Resolve-Path target\debug\examples\measure.exe).Path
$rec = Join-Path $env:TEMP "sm-record-$([guid]::NewGuid())"
New-Item -ItemType Directory $rec -ErrorAction Stop | Out-Null
$net = "$rec\net.etl"; $dns = "$rec\dns.etl"
logman start sm-net -p "Microsoft-Windows-Winsock-AFD" 0x4 0x4 -o $net -ets
logman start sm-dns -p "Microsoft-Windows-DNS-Client" -o $dns -ets
$code = @'
[void][Net.Dns]::GetHostAddresses('example.com')
$l = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0); $l.Start()
$c = [Net.Sockets.TcpClient]::new('127.0.0.1', $l.LocalEndpoint.Port)
$c.Close(); $l.Stop()
'@
$encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($code))
$control = Start-Process powershell -PassThru -Wait -WindowStyle Hidden -ArgumentList '-NoProfile', '-EncodedCommand', $encoded
```

**4.2 ★ 打开插件 13 分钟，不要手动关闭。** 前 3 分钟做下面的检查，其余时间放着不动。

```powershell
& $measure open $exe 780 | Tee-Object -Variable said
```

| # | 动作 | 应该看到 | 结果 |
|---|---|---|---|
| a | 看标题栏与左侧 | 都有「管理员」标记；没有「以管理员重新打开」的按钮（SM-EDGE-106） | |
| b | 走过每一页；设置页按「打开所在文件夹」 | 没有打开，说明是因为正以管理员身份运行（SM-REQ-120） | |
| c | 外观改成「深色」 | 立即生效 | |
| d | 在**一般权限**的 PowerShell（0.1 那个）执行 `& $measure open $exe 5` | 没有第二个窗口，也没有权限提示；原来的窗口来到前面或任务栏按钮闪烁（SM-EDGE-104） | |

**4.3 ★ 停止录制并统计。** 记录的是整台电脑，统计可能要几分钟。

```powershell
logman stop sm-net -ets; logman stop sm-dns -ets
$sm = [int]@($said)[0]; $both = $control.Id, $sm
$n = @(Get-WinEvent -Path $net -Oldest | Where-Object ProcessId -in $both)
$d = @(Get-WinEvent -Path $dns -Oldest | Where-Object ProcessId -in $both)
foreach ($p in $both) {
    $mine = @($n | Where-Object ProcessId -eq $p)
    '{0}: 套接字 {1}，连接 {2}，监听 {3}，全部网络事件 {4}，域名查询 {5}' -f $p,
        @($mine | Where-Object Id -eq 1000).Count,
        @($mine | Where-Object Id -in 1017, 1018, 1020, 1021).Count,
        @($mine | Where-Object Id -eq 1037).Count,
        $mine.Count,
        @($d | Where-Object ProcessId -eq $p).Count
}
```

- 第一行是对照程序：连接、监听、域名查询都要大于 0。有一个是 0，就是没录到，这次不算数。
- 第二行是本插件：五个数字都要是 0（SM-REQ-122、SM-SAFE-09）。

```powershell
if ($rec -like "$env:TEMP\sm-record-*") { Remove-Item -Recurse $rec }
```

**4.4 回到一般权限的 PowerShell** SM-REQ-212

```powershell
& $measure open $exe 120
```

| 动作 | 应该看到 | 结果 |
|---|---|---|
| 看外观与标题 | 是刚才管理员身份改的「深色」；没有「管理员」标记 | |
| 改成「浅色」，点 × 关闭，再执行一次上面的命令 | 还是「浅色」，没有「没有保存」的说明 | |

## 5. 登出（约 3 分钟）SM-EDGE-112、SM-REQ-208

先保存所有工作。

```powershell
& $measure open $exe 1200
```

| # | 动作 | 应该看到 | 结果 |
|---|---|---|---|
| 5.1 | 外观改成「跟随系统」，2 秒内从开始菜单登出 | 插件没有挡住登出，也没有询问 | |
| 5.2 | 重新登录，在工作树根目录执行 0.1 里 `$exe` 与 `$measure` 那两行，再执行上面的命令 | 外观是「跟随系统」；**没有**「上次没有正常结束」的说明 | |

## 6. 休眠的显卡（约 43 分钟，不用人看着）SM-SAFE-13

重新开机，等 10 分钟，关掉其他程序（包括会自己开窗口的，例如编译、浏览器与聊天软件）。执行后不要动电脑。

```powershell
$look  = (Resolve-Path target\debug\examples\look.exe).Path
$trial = (Resolve-Path target\trial-full\release\system-monitor-plugin.exe).Path
& $look gpurest $trial 150 1
```

它先不开任何窗口，连续看 10 分钟。这段时间有过唤醒，就会写 `not valid` 并停下，表示环境还不够安静，这次不算数：再关掉一些程序重做。

没有唤醒才会继续，约再 31 分钟。最后一行是三种情况各 600 秒的唤醒次数：

- `no window` 也必须是 0，否则这次不算数。
- `no window` 是 0 时，`open` 与 `minimized` 也都要是 0。

接着在同样的环境量一次启动时间（约 1 分钟，会连续开关 21 个窗口）SM-REQ-102。`median` 不超过 1,000，`worst` 不超过 2,500：

```powershell
$measure = (Resolve-Path target\debug\examples\measure.exe).Path
& $measure start $trial 21
```

如果出现 `one that sleeps`，表示目前没有休眠的显卡，先等几分钟再试。

| 结果（贴上两个命令的最后一行） | |
|---|---|

## 7. 收拾

关闭窗口后，在工作树根目录删掉验收留下的数据。只删 0.1 之后才建立的文件夹，删除之前会再问一次：

```powershell
$data = "$env:LOCALAPPDATA\SystemMonitor"; $mark = 'target\sm-m1-started.txt'
if ((Test-Path $mark) -and (Test-Path $data) -and (Get-Item $data).CreationTime -ge [datetime](Get-Content $mark)) {
    Get-ChildItem $data
    Remove-Item -Recurse $data -Confirm
    Remove-Item $mark
} else {
    Write-Warning "没有删除：不能确认 $data 是这次验收建立的。"
}
```
