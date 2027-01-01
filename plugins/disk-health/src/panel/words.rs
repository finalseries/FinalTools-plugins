//! What is said, in words.

use disk_smart::ask::{Bus, Lack};
use disk_smart::ata::{self, Attribute};
use disk_smart::nvme::{self, Health};
use disk_smart::verdict::{gib, Finding, Grade, Sata, Unknown, Verdict};
use lang::{tr, trf, Text};

use super::state::{Disk, Now, Trouble};

pub fn grade(of: Option<Grade>) -> &'static str {
    match of {
        Some(Grade::Clear) => tr!("未见告警", "No warnings"),
        Some(Grade::Unknown) => tr!("无法判断", "Unknown"),
        Some(Grade::Attend) => tr!("需留意", "Needs attention"),
        Some(Grade::Backup) => tr!("尽快备份", "Back up soon"),
        None => tr!("未检查", "Not checked"),
    }
}

/// So many of all disks that stand there.
pub fn of_all(of: Grade, n: usize, all: usize) -> String {
    let grade = grade(Some(of));
    if n == all {
        return match of {
            Grade::Clear => trf!("都{grade}", "no warnings"),
            Grade::Unknown => trf!("都{grade}", "status unknown"),
            Grade::Attend if all > 1 => trf!("都{grade}", "all need attention"),
            Grade::Attend => trf!("都{grade}", "needs attention"),
            Grade::Backup if all > 1 => trf!("都{grade}", "back up all of them soon"),
            Grade::Backup => trf!("都{grade}", "back up soon"),
        };
    }
    match of {
        Grade::Clear => trf!("{n} 块{grade}", "{n} with no warnings"),
        Grade::Unknown => trf!("{n} 块{grade}", "{n} with unknown status"),
        Grade::Attend if n > 1 => trf!("{n} 块{grade}", "{n} need attention"),
        Grade::Attend => trf!("{n} 块{grade}", "{n} needs attention"),
        Grade::Backup => trf!("{n} 块{grade}", "{n} to back up soon"),
    }
}

pub fn finding(of: Finding) -> String {
    match of {
        Finding::ReadOnly => tr!(
            "硬盘已经变成只读，不能再写入",
            "The disk has become read-only and can’t be written to anymore."
        ).into(),
        Finding::Unreliable => tr!(
            "硬盘报告自己的可靠性已经下降",
            "The disk reports that it has become less reliable."
        ).into(),
        Finding::ExpectsToFail => tr!(
            "硬盘预测自己很快会出故障",
            "The disk predicts that it will fail soon."
        ).into(),
        Finding::SpareLow(Some((left, least))) if left < least => {
            trf!(
                "备用空间只剩 {left}%，低于硬盘的下限 {least}%",
                "The disk’s available spare is down to {left}%, below its limit of {least}%."
            )
        }
        Finding::SpareLow(Some((left, _))) => trf!(
            "硬盘警告备用空间不足，现在是 {left}%",
            "The disk warns that its available spare is low. It’s {left}% now."
        ),
        Finding::SpareLow(None) => tr!(
            "硬盘警告备用空间不足",
            "The disk warns that its available spare is low."
        ).into(),
        Finding::Temperature(Some(now)) => trf!(
            "温度异常，现在 {now} °C",
            "The temperature is outside the normal range. It’s {now} °C now."
        ),
        Finding::Temperature(None) => tr!(
            "温度异常",
            "The temperature is outside the normal range."
        ).into(),
        Finding::BackupFailed => tr!(
            "断电保护失效，突然断电时可能丢失还没写完的内容",
            "Power-loss protection has failed. If the power goes out, data that’s still being written may be lost."
        ).into(),
        Finding::Other(bits) => trf!(
            "硬盘报告了一个含义不明的警告（代码 {bits:02X}h）",
            "The disk reports a warning whose meaning isn’t known (code {bits:02X}h)."
        ),
        Finding::MediaErrors(n) => trf!(
            zh: ("累计有 {} 次没能正确读写数据", grouped(n)),
            en: ("Data couldn’t be read or written correctly {} so far.", lang::count(n, "time", "times"))
        ),
        Finding::Lost(n) => trf!(
            zh: ("有 {n} 个扇区已经读不出来，里面的内容可能丢失"),
            en: ("{} can’t be read anymore, so data may be lost.", lang::count(n, "sector", "sectors"))
        ),
        Finding::Waiting(n) => trf!(
            zh: ("有 {n} 个扇区暂时无法稳定读取"),
            en: ("{} can’t be read reliably right now.", lang::count(n, "sector", "sectors"))
        ),
        Finding::Moved(n) => trf!(
            zh: ("有 {n} 个坏扇区已经由备用扇区代替"),
            en: ("The disk has replaced {} with spares.", lang::count(n, "bad sector", "bad sectors"))
        ),
        Finding::UsedUp(used) => trf!(
            "用量已达到厂商估计的寿命（{}）",
            "The disk has reached its maker’s estimated life ({}).",
            percent(used)
        ),
    }
}

/// What to do about all of it.
pub fn advice(of: &Verdict) -> &'static str {
    let only = |is: fn(&Finding) -> bool| of.findings.iter().all(is);
    match of.grade {
        Grade::Backup => tr!(
            "先把重要的文件备份到别的地方，再联系厂商。备份之前不要做写入测试。",
            "Back up your important files to another place first, and then contact the maker. Don’t run a write test before you back up."
        ),
        Grade::Attend if only(|f| matches!(f, Finding::Temperature(_))) => {
            tr!(
                "看看散热和风扇，过一会儿再检查一次。",
                "Check the airflow and the fans, and then check the disk again in a while."
            )
        }
        Grade::Attend if only(|f| matches!(f, Finding::UsedUp(_))) => {
            tr!(
                "这不表示硬盘已经坏了。确认重要的文件有备份，可以开始考虑换新的。",
                "This doesn’t mean the disk is broken. Make sure your important files are backed up, and start thinking about a replacement."
            )
        }
        Grade::Attend => tr!(
            "确认重要的文件有备份，过几天再检查一次，看看数字有没有增加。",
            "Make sure your important files are backed up. Check again in a few days to see whether the numbers have gone up."
        ),
        Grade::Clear if of.sata.as_ref().is_some_and(|s| s.turns) => {
            tr!(
                "没有发现坏扇区，硬盘也没有预测故障。这只代表检查的那一刻，重要的文件仍然要有备份。",
                "No bad sectors were found, and the disk doesn’t predict a failure. This only describes the disk at the time of the check, so keep backups of your important files."
            )
        }
        Grade::Clear if of.sata.is_some() => {
            tr!(
                "寿命还没用完，硬盘也没有预测故障。这只代表检查的那一刻，重要的文件仍然要有备份。",
                "The disk hasn’t used up its rated life and doesn’t predict a failure. This only describes the disk at the time of the check, so keep backups of your important files."
            )
        }
        Grade::Clear => tr!(
            "硬盘报告的各项都没有问题。这只代表检查的那一刻，重要的文件仍然要有备份。",
            "Everything the disk reports looks fine. This only describes the disk at the time of the check, so keep backups of your important files."
        ),
        Grade::Unknown => of.unknown.map_or("", unknown),
    }
}

fn unknown(why: Unknown) -> &'static str {
    match why {
        Unknown::Virtual => tr!(
            "这是虚拟硬盘，它报告的数字不代表真正的硬盘。",
            "This is a virtual disk. Its numbers don’t describe a physical disk."
        ),
        Unknown::Bus(Bus::Other(7)) => tr!(
            "通过 USB 连接的硬盘，目前还读不到它的健康数据。",
            "Health data can’t be read from disks connected by USB yet."
        ),
        Unknown::Bus(_) => tr!(
            "这种连接方式，目前还读不到硬盘的健康数据。",
            "Health data can’t be read over this type of connection yet."
        ),
        Unknown::NotAsked => tr!(
            "没有自动检查，检查时可能会让停转的硬盘转起来。",
            "This disk isn’t checked automatically, because a check might make a stopped disk spin up."
        ),
        Unknown::OnlyExpects => {
            tr!(
                "硬盘没有预测自己会出故障，但没有读到更详细的健康数据，不能断定没有问题。",
                "The disk doesn’t predict a failure, but its detailed health data couldn’t be read, so a problem can’t be ruled out."
            )
        }
        Unknown::Kind => tr!(
            "分不清它是机械硬盘还是固态硬盘，同样的数字意思不一样，所以不下结论。",
            "It’s unclear whether this is a hard disk or an SSD. The same numbers mean different things for each, so the disk’s status is unknown."
        ),
        Unknown::Maker => tr!(
            "还不认识这个厂商的记录方式，读不出寿命，所以不下结论。",
            "This maker’s data format isn’t supported yet. The percentage used can’t be read, so the disk’s status is unknown."
        ),
        Unknown::Lack(why) => lack(why),
    }
}

fn lack(why: Lack) -> &'static str {
    match why {
        Lack::Asleep => tr!(
            "硬盘在休眠，已跳过。检查会唤醒它。",
            "The disk is asleep, so it was skipped. Checking it will wake it."
        ),
        Lack::SleepUnknown => tr!(
            "不能确定硬盘是不是在休眠，已跳过。检查可能会唤醒它。",
            "The disk may be asleep, so it was skipped. Checking it might wake it."
        ),
        Lack::Denied => tr!(
            "Windows 不让读取这块硬盘的健康数据。",
            "Windows doesn’t allow this disk’s health data to be read."
        ),
        Lack::NotProvided => tr!(
            "硬盘或它的驱动没有提供健康数据。",
            "The disk or its driver doesn’t provide health data."
        ),
        Lack::Gone => tr!(
            "硬盘已经断开，或换成了另一块。请重新检测。",
            "The disk was disconnected or replaced with another. Rescan the disks."
        ),
        Lack::Unreasonable => tr!(
            "硬盘给出的数据不完整，不能用来判断。",
            "The data from the disk is incomplete, so it can’t be used to judge its health."
        ),
        Lack::Other(_) => tr!(
            "读取时出错，请再检查一次。",
            "Couldn’t read the disk. Check it again."
        ),
    }
}

pub fn trouble(of: Trouble) -> &'static str {
    match of {
        Trouble::Lack(why) => lack(why),
        Trouble::Unknown(why) => unknown(why),
        Trouble::Late => tr!(
            "硬盘没有及时回应，已停止等待。",
            "The disk didn’t respond in time, so the check was stopped."
        ),
        Trouble::Failed => tr!(
            "没能开始检查，请再试一次。",
            "Couldn’t start the check. Try again."
        ),
    }
}

/// Why there is no number on its card, in few words.
pub fn brief(disk: &Disk) -> &'static str {
    let lack = |why| match why {
        Lack::Asleep => tr!("休眠中", "Asleep"),
        Lack::SleepUnknown => tr!("可能在休眠", "May be asleep"),
        Lack::Gone => tr!("已断开", "Disconnected"),
        _ => tr!("没能读取", "Couldn’t read"),
    };
    let unknown = |why| match why {
        Unknown::NotAsked => tr!("未检查", "Not checked"),
        Unknown::Virtual => tr!("虚拟硬盘", "Virtual disk"),
        Unknown::Bus(_) => tr!("读不到健康数据", "No health data"),
        Unknown::OnlyExpects | Unknown::Kind | Unknown::Maker => tr!("无法判断", "Unknown"),
        Unknown::Lack(why) => lack(why),
    };
    match (disk.now, disk.trouble, &disk.seen) {
        (Now::Asked, ..) => tr!("正在检查", "Checking…"),
        (Now::Waits { .. }, ..) => tr!("等待检查", "Waiting"),
        (_, Some(Trouble::Lack(why)), _) => lack(why),
        (_, Some(Trouble::Unknown(why)), _) => unknown(why),
        (_, Some(Trouble::Late), _) => tr!("没有回应", "No response"),
        (_, Some(Trouble::Failed), _) => tr!("没能读取", "Couldn’t read"),
        (_, None, None) => tr!("未检查", "Not checked"),
        // All else that is found comes with a number.
        (_, None, Some(seen)) => seen
            .verdict
            .unknown
            .map_or(tr!("预测会出故障", "Failure predicted"), unknown),
    }
}

pub fn bus(of: Bus) -> Text {
    match of {
        Bus::Nvme => Text::same("NVMe"),
        Bus::Sata => Text::same("SATA"),
        Bus::Other(1) => Text::same("SCSI"),
        Bus::Other(7) => Text::same("USB"),
        Bus::Other(8) => Text::same("RAID"),
        Bus::Other(9) => Text::same("iSCSI"),
        Bus::Other(10) => Text::same("SAS"),
        Bus::Other(12) => Text::new("SD 卡", "SD card"),
        Bus::Other(13) => Text::same("eMMC"),
        Bus::Other(14 | 15) => Text::new("虚拟", "Virtual"),
        Bus::Other(16) => Text::new("存储空间", "Storage Spaces"),
        Bus::Other(19) => Text::same("UFS"),
        Bus::Other(_) => Text::new("其他", "Other"),
    }
}

pub fn percent(used: u8) -> String {
    match used {
        255 => tr!("超过 254%", ">254%").into(),
        used => format!("{used}%"),
    }
}

/// By thousands, as it is written on a disk: 18.2 TB.
pub fn size(bytes: u128) -> String {
    let units = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut unit = 0;
    let mut whole = 1_u128;
    while unit + 1 < units.len() && bytes / whole >= 1000 {
        whole *= 1000;
        unit += 1;
    }
    let tenths = (bytes / (whole / 10).max(1)) as f64 / if whole == 1 { 1.0 } else { 10.0 };
    if tenths >= 100.0 || tenths.fract() == 0.0 {
        format!("{} {}", grouped(tenths as u128), units[unit])
    } else {
        format!("{tenths:.1} {}", units[unit])
    }
}

/// 13,025
pub fn grouped(n: u128) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

pub fn clock((hour, minute): (u16, u16)) -> String {
    format!("{hour:02}:{minute:02}")
}

pub fn letters(of: &[char]) -> String {
    let all: Vec<_> = of.iter().map(|l| format!("{l}:")).collect();
    all.join(" ")
}

/// A name, its number and what it means. There is room for 28 letters of that, and for fewer beside a long number.
pub type Fact = (String, String, String);

/// Under a name that says in English that it is hours.
pub fn hours(n: u128) -> String {
    trf!("{} 小时", "{}", grouped(n))
}

/// Under a name that says what was counted.
fn times(n: u128) -> String {
    trf!("{} 次", "{}", grouped(n))
}

/// What the disk says, the most telling first.
pub fn facts(of: &Verdict) -> Vec<Fact> {
    let warns_at = of.limits.0.or(of.limits.1);
    match (&of.health, &of.sata) {
        (Some(health), _) => log(health, warns_at),
        (None, Some(sata)) => attributes_say(sata, warns_at),
        (None, None) => Vec::new(),
    }
}

fn hot(warns_at: Option<i32>) -> String {
    warns_at.map_or(String::new(), |at| {
        trf!("到 {at} °C 硬盘会警告", "The disk warns at {at} °C")
    })
}

/// Only what is there: with each maker it is something else.
fn attributes_say(of: &Sata, warns_at: Option<i32>) -> Vec<Fact> {
    let count = |id: u8| {
        let of = of.attributes.iter().find(|a| a.id == id && of.turns);
        of.and_then(ata::count)
            .map(|n| trf!(zh: ("{n} 个"), en: ("{}", grouped(n.into()))))
    };
    let about = |n: u32| trf!("约 {}", "About {}", size(gib(n)));
    let reading = &of.reading;
    let source = match of.standard {
        true => tr!("硬盘按标准报告的", "Reported by the disk"),
        false => tr!("按厂商的记录方式换算", "From the maker’s own data"),
    };
    let all = [
        (
            tr!("已用寿命", "Percentage used"),
            of.used.map(percent),
            source.into(),
        ),
        (
            tr!("温度", "Temperature"),
            reading.temperature.map(|t| format!("{t} °C")),
            hot(warns_at),
        ),
        (
            tr!("读不出的扇区", "Uncorrectable sectors"),
            count(0xc6),
            String::new(),
        ),
        (
            tr!("待处理的扇区", "Pending sectors"),
            count(0xc5),
            tr!("暂时无法稳定读取", "Can’t be read reliably").into(),
        ),
        (
            tr!("已代替的坏扇区", "Reallocated sectors"),
            count(0x05),
            tr!("由备用扇区代替", "Replaced with spares").into(),
        ),
        (
            tr!("累计写入", "Data written"),
            reading.written.map(about),
            String::new(),
        ),
        (
            tr!("累计读取", "Data read"),
            reading.read.map(about),
            String::new(),
        ),
        (
            tr!("写入闪存", "NAND written"),
            reading.nand.map(about),
            tr!("比累计写入多是正常的", "Can exceed data written").into(),
        ),
        (
            tr!("通电时间", "Power-on hours"),
            reading.hours.map(|n| hours(n.into())),
            String::new(),
        ),
        (
            tr!("通电次数", "Power cycles"),
            reading.starts.map(|n| times(n.into())),
            String::new(),
        ),
    ];
    let there =
        |(name, is, about): (&'static str, Option<String>, String)| Some((name.into(), is?, about));
    all.into_iter().filter_map(there).collect()
}

/// What an attribute is called with this maker, from CrystalDiskInfo in both languages.
fn name(key: &str, id: u8) -> Option<&'static str> {
    if lang::current() == lang::Lang::Zh {
        return cdi_rules::name(key, id);
    }
    let id = format!("{id:02X}=");
    let mut here = NAMES_EN
        .lines()
        .skip_while(|line| section(line) != Some(key))
        .skip(1)
        .take_while(|line| section(line).is_none());
    here.find_map(|line| line.strip_prefix(&id)).map(str::trim)
}

/// `Language/English.lang` of CrystalDiskInfo, taken as `cdi-rules` takes the Chinese names and at the same commit.
pub const NAMES_EN: &str = include_str!("../../../../crates/cdi-rules/upstream/names-en.txt");

pub fn section(line: &str) -> Option<&str> {
    line.strip_prefix('[')?.split(']').next()
}

/// The attributes as they came, for who knows them.
pub fn attributes(of: &Verdict) -> Vec<Fact> {
    let Some(of) = &of.sata else {
        return Vec::new();
    };
    let row = |a: &Attribute| {
        let name = name(&of.reading.key, a.id).unwrap_or(tr!("厂商自定义", "Vendor specific"));
        let raw = a
            .raw
            .iter()
            .rev()
            .fold(0_u128, |all, b| all << 8 | u128::from(*b));
        let about = trf!("现在 {} · 最差 {}", "Current {} · Worst {}", a.now, a.worst);
        (format!("{:02X} {name}", a.id), raw.to_string(), about)
    };
    of.attributes.iter().map(row).collect()
}

/// What the health log of NVMe says.
fn log(of: &Health, warns_at: Option<i32>) -> Vec<Fact> {
    let units = |n| {
        nvme::bytes(n).map_or(
            tr!("超出可以计算的范围", "Too large to calculate").into(),
            size,
        )
    };
    let hot = hot(warns_at);
    let least = match of.spare {
        None | Some((_, 0)) => String::new(),
        Some((_, least)) => trf!("低于 {least}% 硬盘会警告", "The disk warns below {least}%"),
    };
    let spare = of
        .spare
        .map_or(tr!("数字无效", "Invalid").into(), |(left, _)| {
            format!("{left}%")
        });
    let warns = match of.warning {
        0 => tr!("没有", "None").into(),
        bits => trf!("有（代码 {bits:02X}h）", "Yes (code {bits:02X}h)"),
    };
    let temperature = of
        .temperature
        .map_or(tr!("没有提供", "Not provided").into(), |t| {
            format!("{t} °C")
        });
    let all: [(_, _, &str); 11] = [
        (tr!("硬盘自己的警告", "Critical warning"), warns, ""),
        (
            tr!("已用寿命", "Percentage used"),
            percent(of.used),
            tr!("厂商的估计值", "The maker’s estimate"),
        ),
        (tr!("温度", "Temperature"), temperature, &hot),
        (tr!("备用空间", "Available spare"), spare, &least),
        (
            tr!("数据错误", "Media errors"),
            times(of.media_errors),
            tr!("没能正确读写数据的次数", "Failed reads and writes"),
        ),
        (tr!("累计写入", "Data written"), units(of.units_written), ""),
        (tr!("累计读取", "Data read"), units(of.units_read), ""),
        (
            tr!("通电时间", "Power-on hours"),
            hours(of.hours),
            tr!("可能没算省电状态", "May omit low-power time"),
        ),
        (tr!("通电次数", "Power cycles"), times(of.power_cycles), ""),
        (
            tr!("异常断电", "Unsafe shutdowns"),
            times(of.unsafe_shutdowns),
            tr!("没有正常关机就断电", "Lost power while running"),
        ),
        (
            tr!("错误记录", "Error log entries"),
            trf!("{} 条", "{}", grouped(of.log_entries)),
            tr!("包括不影响数据的小错误", "Includes harmless errors"),
        ),
    ];
    all.map(|(name, is, about)| (name.to_string(), is, about.to_string()))
        .into()
}

/// What it is and where Windows has it.
pub fn about(disk: &Disk) -> Vec<Fact> {
    let number = disk.number.map_or(String::new(), |n| n.to_string());
    let place = [
        fact(tr!("盘符", "Drive letters"), letters(&disk.letters)),
        fact(tr!("磁盘编号", "Disk number"), number),
    ];
    let place = place.into_iter().flatten();
    itself(disk).into_iter().chain(place).collect()
}

fn fact(name: &str, is: String) -> Option<Fact> {
    (!is.is_empty()).then(|| (name.into(), is, String::new()))
}

/// What is the same wherever it is.
fn itself(disk: &Disk) -> Vec<Fact> {
    let Some(seen) = &disk.seen else {
        return Vec::new();
    };
    let of = &seen.report.identity;
    let capacity = seen.report.size.map_or(String::new(), |s| size(s.into()));
    let all = [
        fact(tr!("固件版本", "Firmware version"), of.firmware.clone()),
        fact(tr!("容量", "Capacity"), capacity),
        fact(tr!("连接方式", "Connection"), bus(of.bus).into()),
    ];
    all.into_iter().flatten().collect()
}

/// For somebody who is asked for advice. What tells this disk or this computer from others is not in it, nor its letters.
pub fn summary(disk: &Disk) -> String {
    let mut lines = vec![trf!("硬盘健康：{}", "Disk Health: {}", disk.model())];
    let mut put = |name: &str, is: &str| lines.push(trf!("{name}：{is}", "{name}: {is}"));
    put(tr!("结论", "Status"), grade(disk.grade()));
    if let Some(trouble) = disk.trouble {
        put(tr!("原因", "Reason"), self::trouble(trouble));
    }
    let Some(seen) = &disk.seen else {
        return lines.join("\r\n");
    };
    let at = if disk.trouble.is_some() {
        tr!(
            "以下是上次的结果，检查时间",
            "Results from last time, checked at"
        )
    } else {
        tr!("检查时间", "Checked at")
    };
    put(at, &clock(seen.at));
    for found in &seen.verdict.findings {
        put(tr!("发现", "Found"), &finding(*found));
    }
    if disk.trouble.is_none() && seen.verdict.unknown.is_some() {
        put(tr!("原因", "Reason"), advice(&seen.verdict));
    }
    let facts = facts(&seen.verdict);
    facts
        .into_iter()
        .chain(itself(disk))
        .for_each(|(name, is, _)| put(&name, &is));
    for (name, is, about) in attributes(&seen.verdict) {
        put(&name, &trf!("{is}（{about}）", "{is} ({about})"));
    }
    lines.join("\r\n")
}
