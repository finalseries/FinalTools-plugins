use std::time::Duration;

use ft_plugin_guest::core::ui::{DroppedFile, Kind};

use super::*;
use crate::panel::{of, page, MAKE};

fn job(to: To, results: Vec<Option<Result<PathBuf, Spoken>>>, ended: bool) -> Job {
    Job {
        number: 1,
        to,
        files: (0..results.len())
            .map(|n| format!("C:/a/{n}.heic").into())
            .collect(),
        parts: vec![0.0; results.len()],
        fetched: None,
        lacks: false,
        sizes: (0, 0),
        results,
        ended,
        cancelled: false,
    }
}

fn made() -> Option<Result<PathBuf, Spoken>> {
    Some(Ok("C:/a/x.jpg".into()))
}

/// What Windows said, for one.
fn same(why: &str) -> Spoken {
    Spoken::of(|| why.to_owned())
}

fn failed() -> Option<Result<PathBuf, Spoken>> {
    Some(Err(same("坏了")))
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
                    asks: picked.len().min(2),
                    settings: Settings::default(),
                    has_page,
                    is_elsewhere: !has_page,
                    trouble: Some("x"),
                });
                assert_eq!(tree.check(), Ok(()));
                assert_eq!(tree.find(panel::RING).is_some(), !has_page);
                assert_eq!(tree.find(panel::MENU).is_some(), !has_page);
            }
        }
    }
    for is_elsewhere in [true, false] {
        assert_eq!(page(Settings::default(), is_elsewhere).check(0), Ok(()));
    }
}

#[test]
fn it_says_what_came_of_it() {
    let says = |to, results| job(to, results, true).says();
    assert_eq!(says(To::Jpg, vec![made(), made()]), "已转成 JPG");
    assert_eq!(says(To::OnePdf, vec![made(), None]), "已转成一个 PDF");
    assert_eq!(says(To::Html, vec![made()]), "已转成网页");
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
fn it_says_what_was_done_to_what_stays_of_its_kind() {
    let says = |to, results| job(to, results, true).says();
    assert_eq!(says(To::Turned(90), vec![made()]), "已向右转 90°");
    assert_eq!(says(To::Scaled(50), vec![made()]), "已缩小到 50%");
    assert_eq!(says(To::Scaled(33), vec![made()]), "已缩小到 33%");
    assert_eq!(says(To::Scaled(150), vec![made()]), "已放大到 150%");
    let sized = To::Sized(1920, 1080, true);
    assert_eq!(says(sized, vec![made()]), "已调整到 1920 × 1080");
    let within = To::Sized(1920, 1080, false);
    assert_eq!(says(within, vec![made()]), "已缩小到 1920 × 1080 以内");
    let limit = To::Smaller(Some(1536));
    assert_eq!(says(limit, vec![made()]), "已压缩");
    assert_eq!(says(To::Bare, vec![made(), failed()]), "有 1 个没有做成");
    let going = job(To::Scaled(50), vec![made(), None], false);
    assert_eq!(going.says(), "正在缩小到 50% 1 / 2");

    let mut smaller = job(To::Smaller(None), vec![made(), made()], true);
    assert_eq!(smaller.says(), "已压缩");
    smaller.sizes = (1000, 384);
    assert_eq!(smaller.says(), "已压缩，小了 61%");
    let what = "小了 61%".into();
    let then = "打开文件夹".into();
    assert_eq!(smaller.on_ring(), Say::Done { what, then });
    // Nothing was made of one that is small already, and what was is to be shown.
    smaller.results[0] = Some(Ok(smaller.files[0].clone()));
    assert_eq!(smaller.made(), Some(Path::new("C:/a/x.jpg")));
    smaller.results[1] = Some(Ok(smaller.files[1].clone()));
    smaller.sizes = (0, 0);
    assert_eq!(smaller.says(), "已经够小，没有另存");
}

/// What is on the panel, on the ring, in the menu, on the settings' page and why something failed.
#[test]
fn all_of_it_is_in_english_too() {
    let is_english = |what: String| assert!(!lang::has_chinese(&what), "{what}");
    let each: Vec<To> = (0..=u8::MAX).filter_map(work::numbered).collect();
    lang::with(Lang::En, || {
        let because = |why: &str| Some(Err(same(why)));
        for to in &each {
            for results in [
                vec![None],
                vec![made(), None],
                vec![made(), made()],
                vec![because("Damaged file."), made(), because("x")],
            ] {
                for ended in [true, false] {
                    let job = job(*to, results.clone(), ended);
                    is_english(format!("{:?} {:?}", job.says(), job.on_ring()));
                    let tree = of(&Look {
                        picked: &job.files,
                        offers: &each,
                        job: Some(&job),
                        waiting: 1,
                        asks: 1,
                        settings: Settings {
                            ring: ended,
                            ..Settings::default()
                        },
                        has_page: false,
                        is_elsewhere: false,
                        trouble: None,
                    });
                    assert_eq!(tree.check(), Ok(()));
                    is_english(format!("{tree:?}"));
                }
            }
        }
        for is_elsewhere in [true, false] {
            let page = page(Settings::default(), is_elsewhere);
            assert_eq!(page.check(0), Ok(()));
            is_english(format!("{page:?}"));
        }
        for names in [&["a.pdf", "b.jpg"][..], &["a.pdf"], &["a.mp4"], &["a.docx"]] {
            let files: Vec<PathBuf> = names.iter().map(PathBuf::from).collect();
            is_english(format!("{:?}", parts(&files)));
        }

        let says = |to, results| job(to, results, true).says();
        assert_eq!(says(To::Jpg, vec![made()]), "Converted to JPG");
        assert_eq!(says(To::Turned(90), vec![made()]), "Rotated right 90°");
        let some = vec![made(), failed(), failed()];
        assert_eq!(says(To::Jpg, some), "2 files couldn’t be converted");
        let going = job(To::Scaled(50), vec![made(), None], false);
        assert_eq!(going.says(), "Resizing to 50%, 1 of 2");
        let mut smaller = job(To::Smaller(None), vec![made()], true);
        smaller.sizes = (1000, 384);
        assert_eq!(smaller.says(), "Compressed, 61% smaller");

        use convert_core::Failed::*;
        let unread = [
            NoHeif,
            NoReader,
            Locked,
            NoWords,
            NotPlain,
            NoBackground,
            TooLong,
            TooLarge,
            NotSoSmall,
            NoPictures,
            NoSound,
            NoFfmpeg,
            Offline,
            Damaged,
            Moves,
            Unfit,
            File(std::io::ErrorKind::Other.into()),
            File(std::io::ErrorKind::NotFound.into()),
            File(std::io::ErrorKind::StorageFull.into()),
            File(std::io::Error::from_raw_os_error(5)),
            File(std::io::Error::from_raw_os_error(32)),
            File(std::io::Error::from_raw_os_error(1234)),
        ];
        for (why, file) in unread.iter().map(|why| (why, "a.jpg")).chain(
            ["a.heic", "a.avif", "a.dng", "a.mp4", "a.txt", "a.jpg"].map(|file| (&Unknown, file)),
        ) {
            let why = work::because(why, Some(&file.into()));
            is_english(why.to_string());
            let (what, then) = work::briefly(&why);
            assert!(what.len() <= 20 && !what.ends_with('.'), "{what} {then}");
            // Each begins with what it is, so that there is room for it.
            assert_ne!(what, "Couldn’t convert", "{then}");
        }
        let locked = work::because(&Locked, None);
        assert_eq!(
            work::briefly(&locked),
            ("Locked PDF".into(), "Remove its password".into())
        );
        let error = work::say(&std::io::Error::from_raw_os_error(5));
        assert_eq!(work::briefly(&error).0, "No permission");
        let error = work::say(&std::io::Error::from_raw_os_error(1234));
        let parts = ("Read/write error".into(), "code 1234".into());
        assert_eq!(work::briefly(&error), parts);
        // Of one that is too long for the line above nothing is left out.
        let long = "This is an old .doc file, or it has a password. Save it in Word first";
        let parts = ("Couldn’t convert".into(), long.into());
        assert_eq!(work::briefly(long), parts);
    });
}

#[test]
fn what_is_chosen_in_the_menu_is_done() {
    let (mut hub, _heard) = hub();
    let one = || vec![PathBuf::from("C:/none/a.png")];
    // One alone cannot be put together with anything.
    hub.hear(Word::Menu(one(), work::number(To::OnePdf)));
    assert!(hub.job.is_none() && hub.on_ring.is_none());
    hub.hear(Word::Menu(one(), work::number(To::Bare)));
    assert_eq!(
        (hub.job.as_ref().unwrap().to, hub.on_ring),
        (To::Bare, Some(1))
    );
    hub.hear(Word::Menu(one(), u8::MAX));
    assert!(hub.waiting.is_empty());
}

#[test]
fn what_is_asked_first_is_done_when_it_is_answered() {
    let (mut hub, _heard) = hub();
    let one = || vec![PathBuf::from("C:/none/a.png")];
    let asked = |hub: &mut Hub| hub.hear(Word::Menu(one(), Ask::Size.number()));
    asked(&mut hub);
    assert!(hub.job.is_none() && hub.question.is_some());
    // Another question is asked, and what was said to the one before is not meant for it.
    asked(&mut hub);
    let to = To::Scaled(33);
    hub.hear(Word::Asked(1, Some(to)));
    assert!(hub.job.is_none() && hub.question.is_some());
    hub.hear(Word::Asked(2, Some(to)));
    assert!(hub.question.is_none());
    let job = hub.job.as_ref().unwrap();
    assert_eq!((job.to, &job.files), (to, &one()));
    asked(&mut hub);
    hub.hear(Word::Asked(3, None));
    assert!(hub.question.is_none() && hub.waiting.is_empty());
}

#[test]
fn it_says_it_shorter_on_the_ring() {
    let says = |to, results, ended| job(to, results, ended).on_ring();
    let going = |count: Option<(usize, usize)>, what: &str| Say::Going {
        count,
        part: count.map_or(0.0, |(done, all)| done as f32 / all as f32),
        what: what.into(),
    };
    let failed = |what: &str, then: &str| Say::Failed {
        what: what.into(),
        then: then.into(),
    };
    let because = |why: &str| Some(Err(same(why)));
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
    let some: [&[&str]; 14] = [
        &["a.heic"],
        &["a.heic", "b.png"],
        &["a.pdf"],
        &["a.pdf", "b.pdf"],
        &["a.pdf", "b.jpg"],
        &["a.jpg", "b.jpg"],
        &["a.mkv"],
        &["a.mp4", "b.mov"],
        &["a.ogg"],
        &["a.mp4", "b.wav"],
        &["a.docx"],
        &["a.md"],
        &["a.txt"],
        &["a.docx", "b.md"],
    ];
    for files in some {
        let files: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
        let offered = offers(&files);
        let parts = offered.iter().filter_map(|to| work::on_ring(*to, &files));
        let mut ways: Vec<u16> = parts.map(|p| p.2).collect();
        let all = ways.len();
        ways.sort_unstable();
        ways.dedup();
        assert_eq!(ways.len(), all, "{files:?}");
        assert!(all + 1 >= offered.len() && all > 1, "{files:?}");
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
    let Some(Err(why)) = &job.results[0] else {
        panic!("it did not fail");
    };
    assert_eq!(*why, "意外中断了");
    lang::with(Lang::En, || assert_eq!(*why, "Stopped unexpectedly"));
    let tree = of(&Look {
        picked: &[],
        offers: &[],
        job: Some(job),
        waiting: 0,
        asks: 0,
        settings: Settings::default(),
        has_page: true,
        is_elsewhere: false,
        trouble: None,
    });
    assert!(matches!(
        tree.find(panel::DONE).unwrap().kind,
        Kind::List { .. }
    ));
}

#[test]
fn how_much_of_it_is_done_is_said() {
    let mut film = job(To::Mp4, vec![None], false);
    film.parts[0] = 0.376;
    assert_eq!(film.says(), "正在转成 MP4 37%");
    film.fetched = Some(0.5);
    assert_eq!(film.says(), "正在下载 FFmpeg 50%");
    let going = Say::Going {
        count: None,
        part: 0.5,
        what: "下载 FFmpeg".into(),
    };
    assert_eq!(film.on_ring(), going);
    let mut two = job(To::Mp3, vec![made(), None], false);
    two.parts = vec![0.9, 0.5];
    assert_eq!(two.part(), 0.75);
}

/// The process here is this test's own program, which says nothing: what the real one says is put in.
#[test]
fn it_is_asked_before_ffmpeg_is_fetched() {
    let (mut hub, _heard) = hub();
    let film = || vec![PathBuf::from("C:/none/a.mkv")];
    hub.hear(Word::Chosen(film(), work::number(To::Mp4)));
    hub.add(vec!["C:/none/b.wav".into()], To::Mp3, false);
    hub.hear(Word::Worked(1, Some(News::NoFfmpeg)));
    // Its end is still to come, and would be taken for that of the next one of this number.
    assert!(hub.asks.is_empty() && hub.running.is_some());
    hub.hear(Word::Worked(1, None));
    // The next one goes on meanwhile.
    assert_eq!((hub.asks.len(), hub.job.as_ref().unwrap().number), (1, 2));
    hub.hear(Word::Worked(2, Some(News::NoFfmpeg)));
    hub.hear(Word::Worked(2, None));
    assert_eq!((hub.asks.len(), hub.running.is_some()), (2, false));
    // Without the panel, only what the ring asks can still be answered.
    hub.hear(Word::Close);
    assert_eq!((hub.asks.len(), hub.may_fetch), (1, false));
    hub.hear(Word::Clicked);
    assert_eq!((hub.asks.len(), hub.may_fetch), (0, true));
    assert_eq!(hub.job.as_ref().unwrap().number, 1);
    hub.hear(Word::Worked(1, Some(News::Fetched(0.5))));
    assert_eq!(hub.job.as_ref().unwrap().fetched, Some(0.5));
    hub.hear(Word::Worked(1, Some(News::Part(0, 0.25))));
    assert_eq!(hub.job.as_ref().unwrap().part(), 0.25);
}

/// Regression: what the ring asked and what waited stayed in the language it was said in, and so did why a file failed.
#[test]
fn what_stands_there_is_said_again_in_another_language() {
    let (mut hub, _heard) = hub();
    let english = |hub: &Hub| lang::with(Lang::En, || hub.holds());
    let film = || vec![PathBuf::from("C:/none/a.mkv")];
    hub.add(vec!["C:/none/b.wav".into()], To::Mp3, false);
    hub.hear(Word::Chosen(film(), work::number(To::Mp4)));
    let waits = |what: &str| Say::Going {
        count: None,
        part: 0.0,
        what: what.into(),
    };
    assert_eq!(hub.holds(), Some(waits("等前一批做完")));
    assert_eq!(english(&hub), Some(waits("Waiting")));
    hub.hear(Word::Worked(1, None));
    assert_eq!(english(&hub), Some(waits("Converting to MP4")));
    hub.hear(Word::Worked(2, Some(News::NoFfmpeg)));
    hub.hear(Word::Worked(2, None));
    let asks = Say::Ask {
        what: "Needs FFmpeg".into(),
        then: format!("Download {}", panel::SIZE),
    };
    assert_eq!(english(&hub), Some(asks));
    hub.hear(Word::Language);
    assert_eq!(hub.asks.len(), 1, "it is asked no less than before");
    hub.hear(Word::Clicked);

    // What the work says went through another process.
    let why = work::because(&convert_core::Failed::Locked, None);
    let result = Err([why.zh, why.en]);
    hub.hear(Word::Worked(2, Some(News::Done(Done { file: 0, result }))));
    let said = |hub: &Hub| {
        let job = hub.job.as_ref().unwrap();
        job.results[0].as_ref().unwrap().clone().unwrap_err()
    };
    assert_eq!(said(&hub), "PDF 有密码，先去掉密码再转");
    let english = lang::with(Lang::En, || said(&hub).to_string());
    assert_eq!(english, "Locked PDF. Remove its password.");
    hub.hear(Word::Worked(2, None));
    assert_eq!(hub.holds(), None, "it is done, and nothing is said again");
}

#[test]
fn a_yes_is_for_what_is_still_looking_too() {
    let (mut hub, _heard) = hub();
    hub.add(vec!["C:/none/a.wav".into()], To::Mp3, false);
    hub.add(vec!["C:/none/b.wav".into()], To::Mp3, false);
    hub.hear(Word::Worked(1, Some(News::NoFfmpeg)));
    hub.hear(Word::Worked(1, None));
    hub.hear(Word::Event(Event::Clicked {
        id: panel::FETCH.into(),
    }));
    hub.hear(Word::Worked(2, Some(News::NoFfmpeg)));
    hub.hear(Word::Worked(2, None));
    assert!(hub.asks.is_empty() && hub.running.is_some());
    // It is its turn again, and then the first one's.
    assert_eq!(hub.job.as_ref().unwrap().number, 2);
    assert_eq!(hub.waiting.len(), 1);
}

#[test]
fn no_is_an_answer() {
    let (mut hub, _heard) = hub();
    hub.add(vec!["C:/none/b.wav".into()], To::Mp3, false);
    hub.hear(Word::Worked(1, Some(News::NoFfmpeg)));
    hub.hear(Word::Worked(1, None));
    assert_eq!(hub.asks.len(), 1);
    hub.hear(Word::Event(Event::Clicked {
        id: panel::NOT.into(),
    }));
    assert!(hub.asks.is_empty() && hub.running.is_none() && !hub.may_fetch);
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
    each.fails(&same("没有开始"));
    assert_eq!((each.failed(), each.made().is_some()), (2, true));
    let mut one = job(To::OnePdf, vec![None, None, None], false);
    one.fails(&same("没有开始"));
    one.fails(&same("意外中断了"));
    assert_eq!(one.results, [Some(Err(same("没有开始"))), None, None]);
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
            asks: 0,
            settings: Settings::default(),
            has_page: true,
            is_elsewhere: false,
            trouble: None,
        });
        shots.take([(FromPlugin::Ui { tree }, vec![])]);
        shots.save(name, "");
    };
    let picked = files(&[
        lang::tr!("合同.pdf", "Contract.pdf"),
        lang::tr!("签名页.heic", "Signature Page.heic"),
        lang::tr!("附件 1.png", "Attachment 1.png"),
        lang::tr!("附件 2.png", "Attachment 2.png"),
    ]);
    shoot("files", &picked, None);
    let mut done = job(To::Jpg, vec![], true);
    done.files = files(&[
        lang::tr!("海边.heic", "Seaside.heic"),
        lang::tr!("日落.webp", "Sunset.webp"),
        lang::tr!("夜色.dng", "Night.dng"),
        lang::tr!("海报.tiff", "Poster.tiff"),
    ]);
    let made = |f: &PathBuf| Some(Ok(f.with_extension("jpg")));
    done.results = done.files.iter().map(made).collect();
    shoot("made", &[], Some(&done));
}
