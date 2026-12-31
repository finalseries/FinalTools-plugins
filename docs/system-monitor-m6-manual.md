# 系统监控 M6：你在场的 45 分钟，与重启后的安静测量

分成两段，可以在不同的日子做。每步在「结果」写下通过，或看到、听到了什么。所有命令用一般权限的 PowerShell，不需要管理员身份；用的都是测试版或临时文件夹，不会碰到你自己的设置。

> **状态：先不做，以后可能再做（2026-12-30 决定）。** 下面每一项都是「未执行」，不算通过。要做的时候从这份文件开始：先照「附：重新准备程序」编出当时的程序，再照步骤做。只想做一段的话，先做第二段：它看插件会不会吵醒休眠的显卡、占多少资源，而且只要执行一条命令。

程序与两个脚本放在工作树的 `target\quiet`，不进仓库，清理后就没有了；重新准备的方法在最后。

## 一、你在场（约 45 分钟）

先保存手上的工作。**第 3 段会让电脑睡眠 5 分钟并重启资源管理器；第 2 段会改变剪贴板的内容。**

### 1. 四种对比度主题（约 6 分钟）SM-REQ-140、638

```powershell
powershell -ExecutionPolicy Bypass -File target\quiet\present.ps1
```

它会打开测试版的窗口，约 50 分钟后自己关闭；窗口关掉了就再执行一次。先停在「效能」页。

| # | 动作 | 应该看到 | 结果 |
|---|---|---|---|
| 1.1 | Windows 设置 › 辅助功能 › 对比度主题，依序套用四种 | 每次约 2 秒内跟着变；文字、曲线（一条实线、一条虚线）、斜线的缺口、Tab 的焦点框都看得清楚 | |
| 1.2 | 每一种都换到「进程」页，选取一行 | 选取的行文字看得清楚 | |
| 1.3 | 对比度主题改回「无」 | 恢复原来的样子 | |

### 2. 讲述人的听感（约 25 分钟）

文字已经按讲述人的「语音回顾」逐句核对过，这里只听三件事：**发音对不对、停顿自然不自然、听不听得懂**。按 Win+Ctrl+Enter 打开讲述人，点一下插件窗口，之后只用键盘。

| # | 动作 | 应该听到 | 结果 |
|---|---|---|---|
| 2.1 | 用 Tab 走过「设置」页的控件，把外观改成「深色」再改回来 | 名称、类型，以及新的选中状态 | |
| 2.2 | 「设置」页按「清除诊断记录」，听完按 Esc | 确认框的标题与说明，焦点在「取消」；关闭后焦点回到原来的按钮 | |
| 2.3 | 「进程」页，Tab 到列表，按下方向键几次 | 整行：各栏的名称与值、第几行、已选取。一行会不会太长 | |
| 2.4 | 停在一行上 30 秒 | 没有声音 | |
| 2.5 | 搜索 `csrss`，走到其中一行按 Enter，用上下键走到「路径」 | 「无法取得：需要管理员身份」 | |
| 2.6 | 按 Esc 关闭，搜索 `notepad`（先开一个空白的记事本），选取它，Tab 到「结束进程」按 Enter | 问的是哪一个、会失去什么，焦点在「取消」。**听完按 Esc，不要确认** | |
| 2.7 | 「效能」页，用上下键走过每个项目 | 名称、目前的值或状态 | |
| 2.8 | Tab 到曲线，按左右方向键 | 多久以前、当时的数值；停在缺口时说出原因 | |
| 2.9 | 停在曲线上 30 秒 | 没有声音 | |

再按 Win+Ctrl+Enter 关闭讲述人。

### 3. 资源管理器与睡眠（约 9 分钟）SM-EDGE-110、111、303、604

窗口停在「效能」页，曲线范围选「10 分钟」。

| # | 动作 | 应该看到 | 结果 |
|---|---|---|---|
| 3.1 | 任务管理器 › Windows 资源管理器 › 重新启动 | 任务栏恢复后，插件的按钮还在；窗口可以换页 | |
| 3.2 | 让电脑睡眠，等 5 分钟后唤醒 | 5 秒内可以换页 | |
| 3.3 | 看处理器与磁盘的曲线 | 睡眠那一段是约 5 分钟宽的缺口，之后没有突然的高峰 | |

### 4. 有 USB 磁盘的话（约 3 分钟）SM-REQ-315、SM-EDGE-309、601

| # | 动作 | 应该看到 | 结果 |
|---|---|---|---|
| 4.1 | 停在「效能」页，插上 USB 磁盘，选择它 | 10 秒内出现在磁盘的最后；名称、容量、代号都对 | |
| 4.2 | 安全移除后拔掉 | 10 秒内标出「已移除或已中断」，没有改选别的项目 | |

### 5. 对照任务管理器看独立显卡（约 2 分钟）SM-REQ-318

先打开一个会用到独立显卡的东西，例如全屏播放一部影片或一个 3D 网页，让它一直运行。

| # | 动作 | 应该看到 | 结果 |
|---|---|---|---|
| 5.1 | 「效能」页选独立显卡，旁边打开任务管理器 › 性能 › 同一张显卡，看 1 分钟 | 使用率大致相同（平均相差 5 个百分点以内），专用显存大致相同 | |

点 × 关闭窗口就完成了，临时文件夹会自己删除。

## 二、重启后的安静测量（约 3 小时，不用看着）

SM-SAFE-13、SM-REQ-102、108、331，SM-EDGE-609。

1. 保存工作，**重新启动电脑**并登录。重启会中断所有正在工作的代理，请先确认它们都告一段落。
2. 关掉会自己启动的大程序：编译、浏览器、聊天软件、T3 Code。规格的前提是电脑没有其他工作，而且没有打开窗口时，休眠的显卡自己不会醒。
3. 在工作树根目录执行这一行，然后离开电脑，不要碰键盘与鼠标，也不要关掉屏幕以外的任何东西：

```powershell
powershell -ExecutionPolicy Bypass -File target\quiet\quiet.ps1
```

它会等到开机满 10 分钟，然后依序做：启动 20 次；不开窗口看显卡 10 分钟，再看每一页打开与最小化；用一次显卡之后多久再休眠，以及停在效能页 30 分钟；五页各停 10 分钟的开销，效能页另加最小化 10 分钟；「很大的电脑」三次。最后写 `all done`；有哪一项中途失败，就改写「没有完成」并列出是哪几项。

结果在 `target\quiet\result.txt`，告诉我「量完了」就好，判读由我来做。出现下面的情况时我会判为无效，不会记为通过：不开窗口的 10 分钟里显卡自己醒过，或中途有其他程序占用电脑。

**10 历史记录加入后要多做一次**（SM-SAFE-13、SM-EDGE-1006，10 的自动检查 5）：在有休眠硬盘或休眠显卡的电脑上，后台运行开启，关闭主窗口后看设备 10 分钟，历史记录关闭与开启各一次，两次都不能被唤醒。历史记录另外放在休眠的硬盘上时，再放 90 分钟，确认硬盘照常休眠。

## 附：重新准备程序

在工作树根目录用 PowerShell 执行：

```powershell
cargo build -p system-monitor --release --target-dir target/rt --features trial --bins --examples
cargo test -p system-monitor --release --target-dir target/rt --features trial --test performance --no-run
New-Item -ItemType Directory -Force target\quiet
Copy-Item target\rt\release\system-monitor-plugin.exe target\quiet\system-monitor-trial.exe
Copy-Item target\rt\release\examples\look.exe, target\rt\release\examples\measure.exe target\quiet
```

第二条命令会写出 `performance-….exe` 的位置，把它复制成 `target\quiet\performance.exe`。它会启动 `target\rt\release` 里的程序，所以那个文件夹也要留着。

下面两个脚本存成带 BOM 的 UTF-8，放在 `target\quiet`。

`present.ps1`：

```powershell
# 打开测试版的窗口 50 分钟，数据在临时文件夹，关闭后删除
$t=Join-Path $env:TEMP "sm-manual-$([guid]::NewGuid())"; New-Item -ItemType Directory "$t\data" -ErrorAction Stop | Out-Null
$env:SYSTEM_MONITOR_TRIAL=$t; $env:SYSTEM_MONITOR_DATA="$t\data"
[IO.File]::WriteAllText("$t\data\window.json",'{"area":{"x":80,"y":60,"width":1240,"height":800},"maximized":false,"page":"page-performance"}')
try { & "$PSScriptRoot\measure.exe" open "$PSScriptRoot\system-monitor-trial.exe" 3000 } finally { Remove-Item Env:SYSTEM_MONITOR_TRIAL,Env:SYSTEM_MONITOR_DATA; Start-Sleep 1; if($t -like "$env:TEMP\sm-manual-*"){ Remove-Item -Recurse -Force -LiteralPath $t } }
```

`quiet.ps1`：

```powershell
# 重启后的安静测量（SM-SAFE-13、SM-REQ-331、102、108、SM-EDGE-609），约 3 小时，不用人看着。不需要管理员身份。
# 只开关系统监控自己的窗口，不改任何系统设置；电脑不会睡眠，结束后照原来的设置。
$ErrorActionPreference='Continue'; [Console]::OutputEncoding=[Text.Encoding]::UTF8; $here=$PSScriptRoot; $log="$here\result.txt"
$failed=@()
function say($t){ $l="$(Get-Date -Format HH:mm:ss) $t"; $l; Add-Content -Encoding utf8 -LiteralPath $log $l }
function run($what){ say "== $what"; $global:LASTEXITCODE=-1; & $args[0] @($args | Select-Object -Skip 1) 2>&1 | ForEach-Object { "$_" } | Tee-Object -Variable out | Out-Host; $code=$LASTEXITCODE
 $out | Add-Content -Encoding utf8 -LiteralPath $log; if($code -ne 0){ $script:failed+=$what; say "无效：退出码 $code" } }
Set-Content -Encoding utf8 -LiteralPath $log "began $(Get-Date -Format o)"
$awake=Add-Type -PassThru -Name Stay -Namespace Sm -MemberDefinition '[DllImport("kernel32.dll")] public static extern uint SetThreadExecutionState(uint f);'
[void]$awake::SetThreadExecutionState([uint32]"0x80000001")
$boot=(Get-CimInstance Win32_OperatingSystem).LastBootUpTime
if(((Get-Date)-$boot).TotalHours -gt 1){ say "电脑不是刚重启的（$boot）。照样量，但会写明。" }
$left=600-((Get-Date)-$boot).TotalSeconds; if($left -gt 0){ say "等开机满 10 分钟：还有 $([int]$left) 秒"; Start-Sleep $left }
say "其他程序（处理器时间最多的 12 个）："; Get-Process | Sort-Object CPU -Descending | Select-Object -First 12 | ForEach-Object { say "   $($_.Name) $([int]$_.CPU)" }
$c=@(1..30 | ForEach-Object { Start-Sleep 2; (Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'").PercentProcessorTime } | Where-Object { $null -ne $_ })
if($c.Count -lt 30){ $failed+='处理器负载'; say "无效：处理器负载只取得 $($c.Count) 笔" }
$c=$c | Measure-Object -Average -Maximum
say "一分钟内整台电脑平均 $([math]::Round($c.Average,1))%，最高 $([math]::Round($c.Maximum,1))%"
$look="$here\look.exe"; $measure="$here\measure.exe"; $trial="$here\system-monitor-trial.exe"
run '启动 20 次 SM-REQ-102' $measure start $trial 21
run '休眠的显卡：先 10 分钟不开窗口，再每一页打开与最小化各 150 秒 SM-SAFE-13' $look gpurest $trial 150 1 processes performance settings privacy about
run '用一次之后多久再休眠，以及停在效能页 30 分钟 SM-REQ-331' $look gpusleep $trial 1800
foreach($page in 'processes','performance','settings','privacy','about'){
 $d="$here\data-$page"; Remove-Item -Recurse -Force -LiteralPath $d -ErrorAction SilentlyContinue; New-Item -ItemType Directory -Force "$d\data" | Out-Null
 [IO.File]::WriteAllText("$d\data\window.json",'{"area":{"x":60,"y":60,"width":1240,"height":800},"maximized":false,"page":"page-'+$page+'"}'); [IO.File]::WriteAllText("$d\behind",'')
 $env:SYSTEM_MONITOR_TRIAL=$d; $env:SYSTEM_MONITOR_DATA="$d\data"
 if($page -eq 'performance'){ run "开销，$page，打开与最小化各 10 分钟 SM-REQ-108" $measure cost $trial 600 open minimized } else { run "开销，$page，打开 10 分钟 SM-REQ-108" $measure cost $trial 600 open }
 Remove-Item -Recurse -Force -LiteralPath $d -ErrorAction SilentlyContinue }
$env:SYSTEM_MONITOR_TRIAL=$null; $env:SYSTEM_MONITOR_DATA=$null
foreach($n in 1..3){ run "很大的电脑，第 $n 次 SM-EDGE-609" "$here\performance.exe" --ignored --nocapture --exact a_very_large_computer_can_be_looked_at }
[void]$awake::SetThreadExecutionState([uint32]"0x80000000"); if($failed){ say "没有完成，无效的项目：$($failed -join '；')"; exit 1 }
say 'all done'; "完成。结果在 $log"
```
