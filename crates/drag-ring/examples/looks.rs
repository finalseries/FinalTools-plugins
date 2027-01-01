//! Writes pictures of the ring into the folder it is given: at several sizes of the screen, all it can be. Those of what is
//! opened are first. With `FT_PLUGIN_LANGUAGE=en` they are in English, as they are of the plug-ins.

#[cfg(windows)]
fn main() {
    use drag_ring::look::{Motion, Painter, Scene};
    use drag_ring::{Part, Say};
    let to = std::path::PathBuf::from(std::env::args_os().nth(1).expect("a folder"));
    let is_english = std::env::var("FT_PLUGIN_LANGUAGE").is_ok_and(|l| l == "en");
    let of = |zh: &'static str, en: &'static str| if is_english { en } else { zh };
    let part = |(name, note, way): &(&str, &str, u16)| Part {
        id: 0,
        name: (*name).into(),
        note: (*note).into(),
        way: *way,
        icon: None,
    };
    let four = [
        ("JPG", "", 0),
        ("PNG", "", 90),
        ("PDF", of("合成 1 份", "One file"), 180),
        ("PDF", of("各 1 份", "One each"), 270),
    ];
    let pdf = [
        ("JPG", of("每页 1 张", "1 per page"), 0),
        ("PNG", of("每页 1 张", "1 per page"), 90),
        ("PDF", of("拆成单页", "By page"), 270),
    ];
    let six = [
        ("JPG", "", 0),
        ("WebP", "", 45),
        ("PNG", "", 90),
        ("PDF", of("合成 1 份", "One file"), 180),
        ("PDF", of("各 1 份", "One each"), 270),
        ("GIF", "", 315),
    ];
    let done = |what: &str, then: &str| Say::Done {
        what: what.into(),
        then: then.into(),
    };
    let failed = |what: &str, then: &str| Say::Failed {
        what: what.into(),
        then: then.into(),
    };
    let going = |count: Option<(usize, usize)>, part, what: &str| Say::Going {
        count,
        part,
        what: what.into(),
    };
    let film = [
        ("MP4", "", 0),
        ("GIF", "", 90),
        ("MP3", of("只留声音", "Audio only"), 180),
        ("WebM", "", 270),
    ];
    let word = [
        ("MD", "Markdown", 0),
        ("HTML", of("网页", "Web page"), 90),
        ("TXT", "", 180),
    ];
    let notes = [
        ("Word", "", 0),
        ("HTML", of("网页", "Web page"), 90),
        ("TXT", "", 180),
    ];
    type Row<'a> = (
        &'a [(&'a str, &'a str, u16)],
        usize,
        Option<usize>,
        Option<Say>,
    );
    let rows: Vec<Row> = vec![
        (&four, 12, None, None),
        (&four, 12, Some(0), None),
        (&four, 12, Some(1), None),
        (&four, 12, Some(2), None),
        (&pdf, 1, Some(1), None),
        (&six, 128, None, None),
        (&six, 128, Some(1), None),
        (
            &four,
            12,
            Some(0),
            Some(going(
                Some((5, 12)),
                5.0 / 12.0,
                of("转成 JPG", "Converting to JPG"),
            )),
        ),
        (
            &four,
            1,
            Some(0),
            Some(going(None, 0.0, of("转成 JPG", "Converting to JPG"))),
        ),
        (
            &four,
            1,
            Some(0),
            Some(done(
                of("已转成 JPG", "Converted to JPG"),
                of("打开文件夹", "Open folder"),
            )),
        ),
        (
            &four,
            1,
            Some(0),
            Some(failed(
                of("PDF 有密码", "Locked PDF"),
                of("先去掉密码再转", "Remove its password"),
            )),
        ),
        (
            &four,
            1,
            Some(0),
            Some(failed(
                of("没有转成", "Couldn’t convert"),
                of("这台电脑还不能解码 HEIC", "No HEIC support"),
            )),
        ),
        (&film, 1, Some(0), None),
        (&film, 1, None, None),
        (
            &film,
            1,
            Some(0),
            Some(going(None, 0.37, of("转成 MP4", "Converting to MP4"))),
        ),
        (
            &film,
            1,
            Some(0),
            Some(Say::Ask {
                what: of("还缺 FFmpeg", "Needs FFmpeg").into(),
                then: of("点这里下载 37 MB", "Download 37 MB").into(),
            }),
        ),
        (&word, 1, Some(0), None),
        (&notes, 1, Some(0), None),
    ];
    // What is opened: the plug-ins' own pictures stand for programs.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins");
    let icon = |id: &str| {
        let file = std::fs::File::open(root.join(id).join("icon.png")).unwrap();
        let mut png = png::Decoder::new(std::io::BufReader::new(file));
        png.set_transformations(png::Transformations::ALPHA | png::Transformations::EXPAND);
        let mut png = png.read_info().unwrap();
        let mut dots = vec![0; png.output_buffer_size().unwrap()];
        png.next_frame(&mut dots).unwrap();
        for [r, g, b, a] in dots.as_chunks_mut::<4>().0 {
            let by = |c: u8| (u32::from(c) * u32::from(*a) / 255) as u8;
            (*r, *g, *b) = (by(*r), by(*g), by(*b));
        }
        drag_ring::Icon::new(png.info().width, png.info().height, dots)
    };
    let programs = [
        (of("手柄检测", "Input Test"), "input-check", 0),
        (of("音乐", "Music"), "roon", 90),
        (of("系统监控", "System Monitor"), "system-monitor", 180),
        (of("AI 生图", "AI Images"), "imagegen", 270),
        (of("复古游戏", "Retro Games"), "retro", 45),
        (of("磁盘空间分析工具", "Disk Space"), "disk-space", 135),
        ("LocalSend", "localsend", 225),
        (of("文件编辑器", "File Editor"), "editor", 315),
    ];
    let programs = programs.map(|(name, id, way)| Part {
        icon: icon(id),
        ..part(&(name, "", way))
    });
    let mut painter = Painter::default();
    for scale in [1.0, 1.5, 2.0] {
        let one = |n: usize, many: usize| (many, Some(n));
        let mut scenes = vec![(8, None), (3, Some(1))];
        scenes.extend((0..8).map(|n| one(n, 8)));
        for (n, (many, chosen)) in scenes.into_iter().enumerate() {
            let parts = &programs[..many];
            let motion = Motion::opened(chosen.map(|c| (c, parts[c].way)));
            save(
                &mut painter,
                &to,
                &format!("{scale}-open-{n:02}"),
                &Scene {
                    parts,
                    files: 0,
                    now: motion.now(),
                    say: None,
                    time: 0.4,
                    said: 1.0,
                    dark: false,
                    scale,
                },
            );
        }
        let mut motion = Motion::opens_small();
        for _ in 0..90 {
            motion.step(1.0 / 60.0);
        }
        let say = Say::Opens {
            what: programs[4].name.clone(),
            icon: programs[4].icon.clone(),
        };
        save(
            &mut painter,
            &to,
            &format!("{scale}-opens"),
            &Scene {
                parts: &[],
                files: 0,
                now: motion.now(),
                say: Some(&say),
                time: 0.4,
                said: 1.0,
                dark: false,
                scale,
            },
        );
    }
    for scale in [1.0, 1.25, 1.5, 2.0] {
        for dark in [false, true] {
            for (n, (parts, files, chosen, say)) in rows.iter().enumerate() {
                let parts: Vec<Part> = parts.iter().map(part).collect();
                let mut motion = Motion::opens();
                motion.chooses(chosen.map(|c| (c, parts[c].way)));
                if let Some(say) = say {
                    motion.drops();
                    motion.done(match say {
                        Say::Going { part, .. } => *part,
                        _ => 1.0,
                    });
                }
                for _ in 0..90 {
                    motion.step(1.0 / 60.0);
                }
                let scene = Scene {
                    parts: &parts,
                    files: *files,
                    now: motion.now(),
                    say: say.as_ref(),
                    time: 0.4,
                    said: 1.0,
                    dark,
                    scale,
                };
                let name = format!("{scale}-{}-{n:02}", if dark { "dark" } else { "light" });
                save(&mut painter, &to, &name, &scene);
            }
        }
    }
    // A whole visit, as many pictures as there are.
    let parts: Vec<Part> = four.iter().map(part).collect();
    let mut motion = Motion::opens();
    let mut took = Vec::new();
    painter.forget();
    for n in 0..200 {
        match n {
            30 => motion.chooses(Some((0, 0))),
            60 => motion.chooses(Some((1, 90))),
            90 => motion.drops(),
            _ => {}
        }
        motion.step(1.0 / 60.0);
        let start = std::time::Instant::now();
        let scene = Scene {
            parts: &parts,
            files: 12,
            now: motion.now(),
            say: None,
            time: n as f32 / 60.0,
            said: 0.0,
            dark: false,
            scale: 1.5,
        };
        assert!(painter.paint(&scene).is_some());
        took.push(start.elapsed());
    }
    let phases = [
        ("opens", 0..30),
        ("is there", 30..90),
        ("shrinks", 90..120),
        ("goes on", 120..200),
    ];
    for (name, range) in phases {
        let some = &took[range];
        let all: std::time::Duration = some.iter().sum();
        println!(
            "{name}: {:?} for one, {:?} at most",
            all / some.len() as u32,
            some.iter().max().unwrap()
        );
    }
}

#[cfg(windows)]
fn save(
    painter: &mut drag_ring::look::Painter,
    to: &std::path::Path,
    name: &str,
    scene: &drag_ring::look::Scene,
) {
    let map = painter.paint(scene).unwrap();
    let file = std::fs::File::create(to.join(name.to_owned() + ".png")).unwrap();
    let mut png = png::Encoder::new(file, map.width(), map.height());
    png.set_color(png::ColorType::Rgba);
    let dots = map.pixels().iter().map(|d| d.demultiply());
    let dots: Vec<u8> = dots
        .flat_map(|d| [d.red(), d.green(), d.blue(), d.alpha()])
        .collect();
    png.write_header().unwrap().write_image_data(&dots).unwrap();
}

#[cfg(not(windows))]
fn main() {}
