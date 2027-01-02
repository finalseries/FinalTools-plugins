# 活动统计

统计这台电脑的使用情况：按键和点击次数、鼠标移动距离、每个应用的使用时间。只数次数和时间，不记录你打的文字。

**还没有上架。** 现在有外壳（M1）、数据保存（M2）和按键与鼠标计数（M3）。应用、使用时间、开机时间、网络流量和图表在后面的里程碑里逐步加入。

- 第一次打开时先说明会记录什么、绝不记录什么，选“开始记录”之前什么都不记录。
- 数按键、点击、滚动和光标移动距离。在最前面的窗口权限较高时 Windows 不提供输入，那段时间标成“输入未记录”，不补算。
- 任务栏图标一直显示现在是记录中、已暂停、尚未开始还是无法记录；右键菜单可以打开窗口、暂停或继续、结束。
- 暂停之后不会自己恢复，重新启动电脑也一样。
- 不联网，不需要管理员权限，不装服务、驱动或计划任务。
- 数据放在 `%LOCALAPPDATA%\ActivityStats`，移除时会问要保留还是删除。

和规格不同的地方写在 [SPEC-ADAPTATIONS.md](SPEC-ADAPTATIONS.md)，验收结果写在 [docs/activity-stats-m1.md](../../docs/activity-stats-m1.md) 、[docs/activity-stats-m2.md](../../docs/activity-stats-m2.md) 与 [docs/activity-stats-m3.md](../../docs/activity-stats-m3.md)，每个数据文件的内容写在 [docs/activity-stats-data.md](../../docs/activity-stats-data.md)。

## 开发

```sh
cargo clippy -p activity-stats --all-targets --features trial -- -D warnings
cargo test -p activity-stats
cargo test -p activity-stats --features trial
```

`tests/live.rs` 用 Windows 的模拟输入核对次数，会暂时占用整个屏幕，只能手动执行（见文件开头）。

`trial` 是只给测试用的版本，可以指定数据文件夹，也可以让各种事情失败（见 `src/trial.rs`）。发布的程序里没有它。
