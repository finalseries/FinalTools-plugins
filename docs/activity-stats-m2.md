# 活动统计：M2 统计数据的保存

日期：2027-01-02。对应规格 `02-stats-store`，分两个 PR 做：

1. **格式与引擎**（本文件目前的范围）：怎么写、怎么读、副本、替换、转换、日期与时钟的判断。程序还没有用到它，所以装上去不会产生任何统计文件。
2. **接上外壳**：保存的间隔、失败与损坏时的说明和选择、结束时的询问。还没有做。

每个文件与栏位见[数据说明](activity-stats-data.md)。

## 做法

- 一份内容是几个写好后不再修改的文件，加一个索引。保存时先写新文件，再一步换掉索引，最后删除旧文件（适配变更 D4）。
- 一个月一个文件，还在增加的日子另放一个。所以每次保存只写几千字节，不论有多少年；常驻的进程也不用把全部数据放在内存里。
- 各键次数与总数放在不同的文件，只在规定的时间一起保存。
- 读进来的内容要与「照规则会写出来的」完全一致才接受；校验码、顺序、日期、月份、应用编号有一项不对就当作损坏，不修补、不写入。

## 量到的

2027-01-02，开发用的电脑，发行版编译。数据照 AS-REQ-224：3,652 天，每天 110 种按键、40 个应用、24 小时、4 个网络接口。

| 项目 | 结果 | 门槛 |
|---|---|---|
| 大小 | 14.1 MB，244 个文件；加 3 份副本约 57 MB | 200 MB |
| 启动时从头到尾检查一遍 | 123 毫秒 | 并入启动的 1,000 毫秒 |
| 查任一年的每日合计 | 9 毫秒 | 500 毫秒 |
| 查全部十年，含各键次数 | 102 毫秒 | 1,000 毫秒（AS-EDGE-605） |
| 建立并核对一份副本 | 0.3 秒 | 1 小时内 |
| 每 45 秒保存一次、各键次数每小时一次、一份副本，共一天 | 写入 31 MB | 200 MB |
| 每次保存 | 平均 13 毫秒，最慢 0.74 秒 | 在另一个线程进行 |

写入量是程序交给 Windows 的字节数，不含文件系统自己的记录。用性能监视器量 24 小时留到接上外壳之后。

重做：`cargo test --release -p activity-stats --lib ten_years -- --ignored --nocapture`

## 测过什么

| 条款 | 依据 |
|---|---|
| AS-REQ-201、202，AS-SAFE-05、06 | 格式里没有别的栏位；`which_keys_were_pressed_is_in_no_other_file` 比对两份只有按键不同的数据，差异只出现在各键次数的文件与索引的校验码 |
| AS-REQ-203 | [数据说明](activity-stats-data.md)与 `examples/read-stats.rs` |
| AS-REQ-208 | `single_keys_are_kept_apart_and_only_as_they_are` |
| AS-REQ-209、AS-SAFE-13 | `wherever_it_ends_one_whole_content_is_there`：保存的每一步都当作在那里中断，再读一次。真的强制结束留到第 2 部分 |
| AS-REQ-212 | `what_failed_is_tried_again_without_a_loss` |
| AS-REQ-214～216，AS-EDGE-210 | `when.rs` 的测试，时区与时钟都是模拟的 |
| AS-REQ-218、AS-SAFE-14 | `what_is_damaged_is_known_and_stays_as_it_is`：每个文件各改一位、截短、清空、删除 |
| AS-REQ-219、220，AS-EDGE-213，AS-SAFE-15 | `place/tests.rs`：原件逐字节相同；替换的每一步各中断一次 |
| AS-REQ-221 | `an_earlier_version_is_converted_whole_or_not_at_all`，用测试格式代替旧版 |
| AS-REQ-222 | `copy.rs` 的测试：副本合计相同才算数；只留最近 3 份；没有成功就不删旧的 |
| AS-REQ-224、226 | 见上 |
| AS-REQ-225 | `a_count_stays_at_the_highest_number` |
| AS-EDGE-205 | `only_one_process_may_write` |
| AS-EDGE-206 | `a_later_version_is_not_touched` |
| AS-EDGE-207 | `what_somebody_changed_is_not_written_over` |
| AS-EDGE-211 | `what_is_read_is_what_was_written`：32,767 个字符、表情、反向文字、控制字符、半个字符 |

其余条款（保存间隔、提示、询问、画面）都要等第 2 部分。断电在 M11 用虚拟机补做。

**做的时候发现并改掉的：** 每个文件结尾带有自己的 CRC，索引再对整个文件算一次 CRC，得到的永远是同一个数，等于没有核对。把一个文件换成另一个同样长、也完整的文件就认不出来。现在只算内容的部分，并加了测试。
