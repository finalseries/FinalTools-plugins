# 系统监控 0.2.0：新数值与新界面

规格的改动见 [SPEC-ADAPTATIONS.md](../SPEC-ADAPTATIONS.md) 的 C14～C18。这里写每个数值的来源、实测结果与限制。全部用一般权限读取。

## 1. 来源

| 数值 | 来源 | 什么时候不读 |
|---|---|---|
| 处理器型号、基准频率 | 注册表 `HARDWARE\DESCRIPTION\System\CentralProcessor\0`，只读一次 | |
| 核心、能效核、线程的数量 | `GetLogicalProcessorInformationEx`，只读一次 | |
| 处理器当前频率 | Windows 的计数集「Processor Information」（PerfLib 第 2 版，直接由核心提供），两次读数的差 | 窗口不需要时 |
| 显卡是内显还是独显、各引擎的种类 | `D3DKMTQueryAdapterInfo`，每张只读一次 | 休眠时 |
| 显卡各引擎的使用率，每个程序的份额与显存 | `D3DKMTQueryStatistics` | 休眠时 |
| 显卡温度、频率、功耗 | `D3DKMTQueryAdapterInfo` 的性能数据 | 休眠时，或最近 30 秒没有别的程序用它 |
| 硬盘温度 | `IOCTL_STORAGE_QUERY_PROPERTY`，属性 52 | 休眠时，或最近 30 秒没有别的程序用它；最多每 10 秒一次 |
| 每个程序的网络 | `NtQueryInformationProcess`，类别 76 | 只在进程页与「谁用得最多」需要时读 |

`CallNtPowerInformation` 也有处理器频率，但在测试的电脑上固定不变，没有采用。

## 2. 实测（2027-01-01，Windows 11 组建 26300，约 490 个进程）

- 处理器频率与 `typeperf` 的「Actual Frequency」一致。
- 整张显卡的专用显存与 Windows 计数器「GPU Adapter Memory\Dedicated Usage」完全相同。
- 每个程序的网络：下载比实际少约 20%，上传多 2～9%。约三分之二的进程可以读，其余 Windows 不让看，写原因。经过 VPN、只用 UDP 的程序没有测过。
- 全部数值每秒读一次，连续 20 秒：占全部处理器的 0.15%（未优化的构建，只有读取，不含窗口）。门槛是 2%（SM-REQ-108）。

### 每个程序的显存算哪一个

Windows 对同一个程序有两种数字：

| Windows 计数器 | 所有程序相加（当时整张显卡用了 4.9 GB） | 说明 |
|---|---|---|
| Local Usage | 2.3 GB | 程序当下真正占用的 |
| Dedicated Usage | 11.1 GB | 几个程序共用的，在每个程序里各算一次 |

插件用第一种。第二种相加超过整张显卡的两倍，看不出是谁占着显存。因此同一个程序在别的工具里可能显示得更大。

## 3. 没有试过的

- 会休眠的硬盘；平时会休眠的显卡在别的程序用过之后多久再休眠。规则由单元测试验收，没有在真的设备上量过。
- 只有一张内显、有多张独显，以及 AMD 与 Intel 独立显卡的温度和功耗。
- 不提供温度的硬盘与显卡：写「无法取得」与原因，由造出来的设备验收。
