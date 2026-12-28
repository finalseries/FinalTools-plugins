# 系统监控 M3：讲述人实听清单

约 10 分钟，要有人听。它是 C11 的前提之一：表格按整行朗读，所以要确认每一栏的缺值原因与单独复制都能只靠键盘与声音完成。每步在「结果」写下通过，或听到了什么。

用测试版，设置与诊断记录放在临时文件夹。**第 8～10 步会改变你的剪贴板**，先把要用的内容贴到别处。

## 准备

在工作树根目录用 PowerShell（一般权限）执行。编译约 3 分钟。

```powershell
cargo build --release --bins -p system-monitor --features trial --target-dir target/trial-full
cargo build -p system-monitor --example measure
$trial   = (Resolve-Path target\trial-full\release\system-monitor-plugin.exe).Path
$measure = (Resolve-Path target\debug\examples\measure.exe).Path
$t = Join-Path $env:TEMP "sm-manual-$([guid]::NewGuid())"
New-Item -ItemType Directory "$t\data" -ErrorAction Stop | Out-Null
$env:SYSTEM_MONITOR_TRIAL = $t; $env:SYSTEM_MONITOR_DATA = "$t\data"
Start-Process $measure -ArgumentList 'open', "`"$trial`"", '900' -WindowStyle Hidden
Start-Process notepad
```

按 Win+Ctrl+Enter 打开讲述人，点一下插件窗口，换到「进程」页，之后只用键盘。

## 步骤

| # | 动作 | 应该听到 | 结果 |
|---|---|---|---|
| 1 | 用 Tab 走过搜索栏、查看方式、按钮与栏位标题 | 名称、类型，以及哪一种查看方式已选中、目前依哪一栏排序 | |
| 2 | 按 Ctrl+F，输入 `notepad`，停一秒 | 「符合 … 个，共 … 个进程」，只读一次 | |
| 3 | Tab 到列表，按下方向键 | 整行：各栏的名称与值、第几行与总行数、已选取 | |
| 4 | 停在这一行，60 秒不碰键盘 | **没有声音** | |
| 5 | 清除搜索，把查看方式改成「树状」，在有子项的一行按左、右方向键 | 层级，以及收合、展开 | |
| 6 | 搜索 `csrss`，走到其中一行按 Enter | 打开「详细资料」；没有值的栏位读出「无法取得」 | |
| 7 | 在详细资料里用上下键走到「路径」与「命令行」 | 栏名、状态与**原因**（需要管理员身份） | |
| 8 | 搜索 `notepad`，按 Enter 打开详细资料，走到「内存」，按 Ctrl+C | 「已复制」 | |
| 9 | 走到「命令行」，按 Ctrl+C | 说明没有复制，并指出要用「复制命令行」 | |
| 10 | Tab 到「复制命令行」，按 Enter；如果出现询问，选「复制原始内容」 | 说明已复制、可能含有密码、不进入历史记录 | |
| 11 | 按 Win+V 查看 | 历史记录里有第 8 步的内容，**没有**命令行（历史记录没有打开时，写「没有打开」） | |
| 12 | 选取记事本的那一行，再关掉记事本 | 「选取的进程已结束」，只读一次 | |

## 收拾

再按 Win+Ctrl+Enter 关闭讲述人，点 × 关闭窗口。

```powershell
Remove-Item Env:SYSTEM_MONITOR_TRIAL, Env:SYSTEM_MONITOR_DATA
if ($t -like "$env:TEMP\sm-manual-*") { Remove-Item -Recurse $t }
```
