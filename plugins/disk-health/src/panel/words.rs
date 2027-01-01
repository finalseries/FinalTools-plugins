//! What is said, in words.

use disk_smart::ask::{Bus, Lack};
use disk_smart::ata::{self, Attribute};
use disk_smart::nvme::{self, Health};
use disk_smart::verdict::{gib, Finding, Grade, Sata, Unknown, Verdict};

use super::state::{Disk, Now, Trouble};

pub fn grade(of: Option<Grade>) -> &'static str {
    match of {
        Some(Grade::Clear) => "未见告警",
        Some(Grade::Unknown) => "无法判断",
        Some(Grade::Attend) => "需留意",
        Some(Grade::Backup) => "尽快备份",
        None => "未检查",
    }
}

pub fn finding(of: Finding) -> String {
    match of {
        Finding::ReadOnly => "硬盘已经变成只读，不能再写入".into(),
        Finding::Unreliable => "硬盘报告自己的可靠性已经下降".into(),
        Finding::ExpectsToFail => "硬盘预测自己很快会出故障".into(),
        Finding::SpareLow(Some((left, least))) if left < least => {
            format!("备用空间只剩 {left}%，低于硬盘的下限 {least}%")
        }
        Finding::SpareLow(Some((left, _))) => format!("硬盘警告备用空间不足，现在是 {left}%"),
        Finding::SpareLow(None) => "硬盘警告备用空间不足".into(),
        Finding::Temperature(Some(now)) => format!("温度异常，现在 {now} °C"),
        Finding::Temperature(None) => "温度异常".into(),
        Finding::BackupFailed => "断电保护失效，突然断电时可能丢失还没写完的内容".into(),
        Finding::Other(bits) => format!("硬盘报告了一个含义不明的警告（代码 {bits:02X}h）"),
        Finding::MediaErrors(n) => format!("累计有 {} 次没能正确读写数据", grouped(n)),
        Finding::Lost(n) => format!("有 {n} 个扇区已经读不出来，里面的内容可能丢失"),
        Finding::Waiting(n) => format!("有 {n} 个扇区暂时无法稳定读取"),
        Finding::Moved(n) => format!("有 {n} 个坏扇区已经由备用扇区代替"),
        Finding::UsedUp(used) => format!("用量已达到厂商估计的寿命（{}）", percent(used)),
    }
}

/// What to do about all of it.
pub fn advice(of: &Verdict) -> &'static str {
    let only = |is: fn(&Finding) -> bool| of.findings.iter().all(is);
    match of.grade {
        Grade::Backup => "先把重要的文件备份到别的地方，再联系厂商。备份之前不要做写入测试。",
        Grade::Attend if only(|f| matches!(f, Finding::Temperature(_))) => {
            "看看散热和风扇，过一会儿再检查一次。"
        }
        Grade::Attend if only(|f| matches!(f, Finding::UsedUp(_))) => {
            "这不表示硬盘已经坏了。确认重要的文件有备份，可以开始考虑换新的。"
        }
        Grade::Attend => "确认重要的文件有备份，过几天再检查一次，看看数字有没有增加。",
        Grade::Clear if of.sata.as_ref().is_some_and(|s| s.turns) => {
            "没有发现坏扇区，硬盘也没有预测故障。这只代表检查的那一刻，重要的文件仍然要有备份。"
        }
        Grade::Clear if of.sata.is_some() => {
            "寿命还没用完，硬盘也没有预测故障。这只代表检查的那一刻，重要的文件仍然要有备份。"
        }
        Grade::Clear => "硬盘报告的各项都没有问题。这只代表检查的那一刻，重要的文件仍然要有备份。",
        Grade::Unknown => of.unknown.map_or("", unknown),
    }
}

fn unknown(why: Unknown) -> &'static str {
    match why {
        Unknown::Virtual => "这是虚拟硬盘，它报告的数字不代表真正的硬盘。",
        Unknown::Bus(Bus::Other(7)) => "通过 USB 连接的硬盘，目前还读不到它的健康数据。",
        Unknown::Bus(_) => "这种连接方式，目前还读不到硬盘的健康数据。",
        Unknown::NotAsked => "没有自动检查，检查时可能会让停转的硬盘转起来。",
        Unknown::OnlyExpects => {
            "硬盘没有预测自己会出故障，但没有读到更详细的健康数据，不能断定没有问题。"
        }
        Unknown::Kind => "分不清它是机械硬盘还是固态硬盘，同样的数字意思不一样，所以不下结论。",
        Unknown::Maker => "还不认识这个厂商的记录方式，读不出寿命，所以不下结论。",
        Unknown::Lack(why) => lack(why),
    }
}

fn lack(why: Lack) -> &'static str {
    match why {
        Lack::Asleep => "硬盘在休眠，已跳过。检查会唤醒它。",
        Lack::SleepUnknown => "不能确定硬盘是不是在休眠，已跳过。检查可能会唤醒它。",
        Lack::Denied => "Windows 不让读取这块硬盘的健康数据。",
        Lack::NotProvided => "硬盘或它的驱动没有提供健康数据。",
        Lack::Gone => "硬盘已经断开，或换成了另一块。请重新检测。",
        Lack::Unreasonable => "硬盘给出的数据不完整，不能用来判断。",
        Lack::Other(_) => "读取时出错，请再检查一次。",
    }
}

pub fn trouble(of: Trouble) -> &'static str {
    match of {
        Trouble::Lack(why) => lack(why),
        Trouble::Unknown(why) => unknown(why),
        Trouble::Late => "硬盘没有及时回应，已停止等待。",
        Trouble::Failed => "没能开始检查，请再试一次。",
    }
}

/// Why there is no number on its card, in few words.
pub fn brief(disk: &Disk) -> &'static str {
    let lack = |why| match why {
        Lack::Asleep => "休眠中",
        Lack::SleepUnknown => "可能在休眠",
        Lack::Gone => "已断开",
        _ => "没能读取",
    };
    let unknown = |why| match why {
        Unknown::NotAsked => "未检查",
        Unknown::Virtual => "虚拟硬盘",
        Unknown::Bus(_) => "读不到健康数据",
        Unknown::OnlyExpects | Unknown::Kind | Unknown::Maker => "无法判断",
        Unknown::Lack(why) => lack(why),
    };
    match (disk.now, disk.trouble, &disk.seen) {
        (Now::Asked, ..) => "正在检查",
        (Now::Waits { .. }, ..) => "等待检查",
        (_, Some(Trouble::Lack(why)), _) => lack(why),
        (_, Some(Trouble::Unknown(why)), _) => unknown(why),
        (_, Some(Trouble::Late), _) => "没有回应",
        (_, Some(Trouble::Failed), _) => "没能读取",
        (_, None, None) => "未检查",
        // All else that is found comes with a number.
        (_, None, Some(seen)) => match (seen.verdict.unknown, seen.verdict.findings.first()) {
            (Some(why), _) => unknown(why),
            (None, Some(Finding::UsedUp(_))) => "已到估计寿命",
            (None, _) => "预测会出故障",
        },
    }
}

pub fn bus(of: Bus) -> &'static str {
    match of {
        Bus::Nvme => "NVMe",
        Bus::Sata => "SATA",
        Bus::Other(1) => "SCSI",
        Bus::Other(7) => "USB",
        Bus::Other(8) => "RAID",
        Bus::Other(9) => "iSCSI",
        Bus::Other(10) => "SAS",
        Bus::Other(12) => "SD 卡",
        Bus::Other(13) => "eMMC",
        Bus::Other(14 | 15) => "虚拟",
        Bus::Other(16) => "存储空间",
        Bus::Other(19) => "UFS",
        Bus::Other(_) => "其他",
    }
}

pub fn percent(used: u8) -> String {
    match used {
        255 => "超过 254%".into(),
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

/// A name, its number and what it means.
pub type Fact = (String, String, String);

pub fn hours(n: u128) -> String {
    format!("{} 小时", grouped(n))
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
    warns_at.map_or(String::new(), |at| format!("到 {at} °C 硬盘会警告"))
}

/// Only what is there: with each maker it is something else.
fn attributes_say(of: &Sata, warns_at: Option<i32>) -> Vec<Fact> {
    let count = |id: u8| {
        let of = of.attributes.iter().find(|a| a.id == id && of.turns);
        of.and_then(ata::count).map(|n| format!("{n} 个"))
    };
    let about = |n: u32| format!("约 {}", size(gib(n)));
    let reading = &of.reading;
    let source = match of.standard {
        true => "硬盘按标准报告的",
        false => "按厂商的记录方式换算",
    };
    let all = [
        ("已用寿命", of.used.map(percent), source.into()),
        (
            "温度",
            reading.temperature.map(|t| format!("{t} °C")),
            hot(warns_at),
        ),
        ("读不出的扇区", count(0xc6), String::new()),
        ("待处理的扇区", count(0xc5), "暂时无法稳定读取".into()),
        ("已代替的坏扇区", count(0x05), "由备用扇区代替".into()),
        ("累计写入", reading.written.map(about), String::new()),
        ("累计读取", reading.read.map(about), String::new()),
        (
            "写入闪存",
            reading.nand.map(about),
            "比累计写入多是正常的".into(),
        ),
        (
            "通电时间",
            reading.hours.map(|n| hours(n.into())),
            String::new(),
        ),
        (
            "通电次数",
            reading.starts.map(|n| format!("{} 次", grouped(n.into()))),
            String::new(),
        ),
    ];
    let there =
        |(name, is, about): (&'static str, Option<String>, String)| Some((name.into(), is?, about));
    all.into_iter().filter_map(there).collect()
}

/// The attributes as they came, for who knows them.
pub fn attributes(of: &Verdict) -> Vec<Fact> {
    let Some(of) = &of.sata else {
        return Vec::new();
    };
    let row = |a: &Attribute| {
        let name = cdi_rules::name(&of.reading.key, a.id).unwrap_or("厂商自定义");
        let raw = a
            .raw
            .iter()
            .rev()
            .fold(0_u128, |all, b| all << 8 | u128::from(*b));
        let about = format!("现在 {} · 最差 {}", a.now, a.worst);
        (format!("{:02X} {name}", a.id), raw.to_string(), about)
    };
    of.attributes.iter().map(row).collect()
}

/// What the health log of NVMe says.
fn log(of: &Health, warns_at: Option<i32>) -> Vec<Fact> {
    let units = |n| nvme::bytes(n).map_or("超出可以计算的范围".into(), size);
    let times = |n| format!("{} 次", grouped(n));
    let hot = hot(warns_at);
    let least = match of.spare {
        None | Some((_, 0)) => String::new(),
        Some((_, least)) => format!("低于 {least}% 硬盘会警告"),
    };
    let spare = of
        .spare
        .map_or("数字无效".into(), |(left, _)| format!("{left}%"));
    let warns = match of.warning {
        0 => "没有".into(),
        bits => format!("有（代码 {bits:02X}h）"),
    };
    let temperature = of
        .temperature
        .map_or("没有提供".into(), |t| format!("{t} °C"));
    let all: [(_, _, &str); 11] = [
        ("硬盘自己的警告", warns, ""),
        ("已用寿命", percent(of.used), "厂商的估计值"),
        ("温度", temperature, &hot),
        ("备用空间", spare, &least),
        ("数据错误", times(of.media_errors), "没能正确读写数据的次数"),
        ("累计写入", units(of.units_written), ""),
        ("累计读取", units(of.units_read), ""),
        ("通电时间", hours(of.hours), "可能没算省电状态"),
        ("通电次数", times(of.power_cycles), ""),
        ("异常断电", times(of.unsafe_shutdowns), "没有正常关机就断电"),
        (
            "错误记录",
            format!("{} 条", grouped(of.log_entries)),
            "包括不影响数据的小错误",
        ),
    ];
    all.map(|(name, is, about)| (name.to_string(), is, about.to_string()))
        .into()
}

pub fn about(disk: &Disk) -> Vec<Fact> {
    let mut all = Vec::new();
    let mut put = |name: &str, is: String| {
        if !is.is_empty() {
            all.push((name.to_string(), is, String::new()));
        }
    };
    if let Some(seen) = &disk.seen {
        put("固件版本", seen.report.identity.firmware.clone());
        put(
            "容量",
            seen.report.size.map_or(String::new(), |s| size(s.into())),
        );
        put("连接方式", bus(seen.report.identity.bus).into());
    }
    put("盘符", letters(&disk.letters));
    put(
        "磁盘编号",
        disk.number.map_or(String::new(), |n| n.to_string()),
    );
    all
}

/// For somebody who is asked for advice. What tells this disk or this computer from others is not in it, nor its letters.
pub fn summary(disk: &Disk) -> String {
    let mut lines = vec![format!("硬盘健康：{}", disk.model())];
    let mut put = |name: &str, is: &str| lines.push(format!("{name}：{is}"));
    put("结论", grade(disk.grade()));
    if let Some(trouble) = disk.trouble {
        put("原因", self::trouble(trouble));
    }
    let Some(seen) = &disk.seen else {
        return lines.join("\r\n");
    };
    let at = if disk.trouble.is_some() {
        "以下是上次的结果，检查时间"
    } else {
        "检查时间"
    };
    put(at, &clock(seen.at));
    for found in &seen.verdict.findings {
        put("发现", &finding(*found));
    }
    if disk.trouble.is_none() && seen.verdict.unknown.is_some() {
        put("原因", advice(&seen.verdict));
    }
    let facts = facts(&seen.verdict);
    let about = about(disk)
        .into_iter()
        .filter(|(name, ..)| !["盘符", "磁盘编号"].contains(&name.as_str()));
    facts
        .into_iter()
        .chain(about)
        .chain(attributes(&seen.verdict))
        .for_each(|(name, is, _)| put(&name, &is));
    lines.join("\r\n")
}
