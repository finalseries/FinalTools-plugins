use std::time::Duration;

use ft_plugin_guest::core::ui::{DroppedFile, Kind};

use super::*;
use crate::panel::{of, page, MAKE};

fn job(to: To, results: Vec<Option<Result<PathBuf, String>>>, ended: bool) -> Job {
    Job {
        number: 1,
        to,
        files: (0..results.len())
            .map(|n| format!("C:/a/{n}.heic").into())
            .collect(),
        results,
        ended,
        cancelled: false,
    }
}

fn made() -> Option<Result<PathBuf, String>> {
    Some(Ok("C:/a/x.jpg".into()))
}

fn failed() -> Option<Result<PathBuf, String>> {
    Some(Err("坏了".into()))
}

#[test]
fn every_panel_is_one_the_host_takes() {
    let picked: Vec<PathBuf> = (0..2000).map(|n| format!("C:/{n}长.png").into()).collect();
    let many = job(
        To::Jpg,
        (0..2000)
            .map(|n| if n % 2 == 0 { made() } else { failed() })
            .collect(),
        false,
    );
    let jobs = [
        None,
        Some(many),
        Some(job(To::OnePdf, vec![made(), None, None], true)),
        Some(job(To::Pages, vec![failed()], true)),
    ];
    for job in &jobs {
        for picked in [&picked[..], &picked[..1], &[]] {
            for has_page in [true, false] {
                let tree = of(&Look {
                    picked,
                    offers: &offers(picked),
                    job: job.as_ref(),
                    waiting: 2,
                    settings: Settings::default(),
                    has_page,
                    trouble: Some("x"),
                });
                assert_eq!(tree.check(), Ok(()));
                assert_eq!(tree.find(panel::RING).is_some(), !has_page);
            }
        }
    }
    assert_eq!(page(Settings::default()).check(0), Ok(()));
}

#[test]
fn it_says_what_came_of_it() {
    let says = |to, results| job(to, results, true).says();
    assert_eq!(says(To::Jpg, vec![made(), made()]), "已转成 JPG");
    assert_eq!(says(To::OnePdf, vec![made(), None]), "已转成一个 PDF");
    assert_eq!(
        says(To::Jpg, vec![made(), failed(), failed()]),
        "有 2 个没有转成"
    );
    assert_eq!(says(To::Jpg, vec![failed()]), "没有转成");
    assert_eq!(
        job(To::Jpg, vec![made(), None], false).says(),
        "正在转换 1 / 2"
    );
}

#[test]
fn it_says_it_shorter_on_the_ring() {
    let says = |to, results, ended| job(to, results, ended).on_ring();
    let going = |count, what: &str| Say::Going {
        count,
        what: what.into(),
    };
    let failed = |what: &str, then: &str| Say::Failed {
        what: what.into(),
        then: then.into(),
    };
    let because = |why: &str| Some(Err(why.into()));
    assert_eq!(
        says(To::Jpg, vec![made(), None], false),
        going(Some((1, 2)), "转成 JPG")
    );
    assert_eq!(says(To::Png, vec![None], false), going(None, "转成 PNG"));
    assert_eq!(
        says(To::OnePdf, vec![None, None], false),
        going(None, "合成 PDF")
    );
    assert_eq!(
        says(To::Jpg, vec![made()], true),
        Say::Done {
            what: "已转成 JPG".into(),
            then: "打开文件夹".into()
        }
    );
    assert_eq!(
        says(To::Jpg, vec![because("PDF 有密码，先去掉密码再转")], true),
        failed("PDF 有密码", "先去掉密码再转")
    );
    let long = "这台电脑还不能解码 HEIC：在微软商店安装「HEIF 图像扩展」后再试";
    assert_eq!(
        says(To::Jpg, vec![because(long)], true),
        failed("没有转成", "这台电脑还不能解码 HEIC")
    );
    assert_eq!(
        says(To::Jpg, vec![because("读写失败（错误 5）")], true),
        failed("读写失败", "错误 5")
    );
    assert_eq!(
        says(To::Jpg, vec![made(), self::failed()], true),
        failed("1 个没转成", "打开面板查看")
    );
}

#[test]
fn everything_has_its_own_place_on_the_ring() {
    let some: [&[&str]; 6] = [
        &["a.heic"],
        &["a.heic", "b.png"],
        &["a.pdf"],
        &["a.pdf", "b.pdf"],
        &["a.pdf", "b.jpg"],
        &["a.jpg", "b.jpg"],
    ];
    for files in some {
        let files: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
        let offered = offers(&files);
        let mut ways: Vec<u16> = offered
            .iter()
            .map(|to| work::on_ring(*to, &files).2)
            .collect();
        ways.sort_unstable();
        ways.dedup();
        assert_eq!(ways.len(), offered.len(), "{files:?}");
    }
}

#[test]
fn the_manifest_is_one_the_host_takes() {
    let manifest = include_str!("../../plugin.json");
    let plugin = ft_plugin_guest::core::manifest::decode(manifest).unwrap();
    assert_eq!(plugin.version.to_string(), env!("CARGO_PKG_VERSION"));
}

/// Without a ring: that is for a desktop.
fn hub() -> (Hub, Receiver<Word>) {
    let (words, heard) = channel();
    let nowhere = std::env::temp_dir().join("convert-none");
    (Hub::new(&nowhere, words), heard)
}

#[test]
fn what_was_dropped_waits_until_it_is_said_what_it_becomes() {
    let (mut hub, _heard) = hub();
    let file = |name: &str| DroppedFile {
        file: ft_plugin_guest::core::protocol::FileId(0),
        name: name.into(),
        size: 1,
        path: Some(format!("C:/none/{name}")),
    };
    for names in [["a.png", "b.png"], ["b.png", "c.heic"]] {
        let files = names.map(file).to_vec();
        hub.hear(Word::Event(Event::Dropped {
            id: panel::FILES.into(),
            files,
        }));
    }
    assert_eq!(hub.picked.len(), 3);
    assert!(hub.job.is_none());
    hub.hear(Word::Event(Event::Clicked {
        id: panel::CLEAR.into(),
    }));
    assert!(hub.picked.is_empty());
    hub.hear(Word::Event(Event::Clicked {
        id: format!("{MAKE}0"),
    }));
    assert!(hub.job.is_none(), "there is nothing to do");
}

/// The test's own program answers nothing that makes sense and ends, as one that crashed.
#[test]
fn work_that_breaks_off_is_said_to() {
    let (mut hub, heard) = hub();
    hub.hear(Word::Chosen(
        vec!["C:/none/a.png".into(), "C:/none/b.png".into()],
        0,
    ));
    hub.hear(Word::Chosen(vec!["C:/none/c.png".into()], 1));
    assert_eq!(hub.waiting.len(), 1);
    while hub.running.is_some() {
        hub.hear(heard.recv_timeout(Duration::from_secs(20)).unwrap());
    }
    // The ring tells of what was dropped on it last.
    assert_eq!(hub.on_ring, Some(2));
    let job = hub.job.as_ref().unwrap();
    assert_eq!((job.to, job.ended, job.failed()), (To::Png, true, 1));
    assert_eq!(job.results[0], Some(Err("转换时意外中断".into())));
    let tree = of(&Look {
        picked: &[],
        offers: &[],
        job: Some(job),
        waiting: 0,
        settings: Settings::default(),
        has_page: true,
        trouble: None,
    });
    assert!(matches!(
        tree.find(panel::DONE).unwrap().kind,
        Kind::List { .. }
    ));
}

#[test]
fn pages_are_in_the_order_of_their_names() {
    let mut names = ["页10", "B", "页2", "a10", "页2 (1)", "1", "a9"];
    names.sort_by_cached_key(|n| in_order(n));
    assert_eq!(names, ["1", "a9", "a10", "B", "页2", "页2 (1)", "页10"]);
    let (large, small) = ("9".repeat(40), format!("00{}", "8".repeat(40)));
    let mut names = [large.as_str(), &small, "0", "10"];
    names.sort_by_cached_key(|n| in_order(n));
    assert_eq!(names, ["0", "10", &small, &large]);
}

#[test]
fn what_never_began_failed_for_all_of_it() {
    let mut each = job(To::Jpg, vec![made(), None, None], false);
    each.fails("没有开始");
    assert_eq!((each.failed(), each.made().is_some()), (2, true));
    let mut one = job(To::OnePdf, vec![None, None, None], false);
    one.fails("没有开始");
    one.fails("转换时意外中断");
    assert_eq!(one.results, [Some(Err("没有开始".into())), None, None]);
}

#[test]
fn the_ring_shows_what_was_made_of_what_was_dropped_on_it() {
    let (mut hub, _heard) = hub();
    let mut first = job(To::Jpg, vec![made()], true);
    hub.on_ring = Some(1);
    hub.job = Some(first);
    hub.say();
    assert_eq!(hub.ring_made, Some("C:/a/x.jpg".into()));
    // Another piece of work, from the panel, changes nothing of it, nor does closing the panel.
    first = job(To::Jpg, vec![Some(Ok("C:/b/y.jpg".into()))], true);
    first.number = 2;
    hub.job = Some(first);
    hub.say();
    hub.hear(Word::Close);
    assert_eq!(hub.ring_made, Some("C:/a/x.jpg".into()));
}

#[test]
#[ignore = "writes the panels of the store's pictures: tools/shots.ps1"]
fn store_shots() {
    use ft_plugin_guest::core::protocol::FromPlugin;
    let Some(mut shots) = ft_plugin_run::shots::Shots::of("convert") else {
        return;
    };
    let files = |names: &[&str]| -> Vec<PathBuf> {
        let file = |n: &&str| Path::new("C:/素材").join(n);
        names.iter().map(file).collect()
    };
    let mut shoot = |name, picked: &[PathBuf], job: Option<&Job>| {
        let tree = of(&Look {
            picked,
            offers: &offers(picked),
            job,
            waiting: 0,
            settings: Settings::default(),
            has_page: true,
            trouble: None,
        });
        shots.take([(FromPlugin::Ui { tree }, vec![])]);
        shots.save(name, "");
    };
    let picked = files(&["合同.pdf", "签名页.heic", "附件 1.png", "附件 2.png"]);
    shoot("files", &picked, None);
    let mut done = job(To::Jpg, vec![], true);
    done.files = files(&["海边.heic", "日落.webp", "夜色.dng", "海报.tiff"]);
    let made = |f: &PathBuf| Some(Ok(f.with_extension("jpg")));
    done.results = done.files.iter().map(made).collect();
    shoot("made", &[], Some(&done));
}
