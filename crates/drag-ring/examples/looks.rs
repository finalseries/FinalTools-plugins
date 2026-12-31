//! Writes pictures of the ring into the folder it is given: at several sizes of the screen, all it can be.

#[cfg(windows)]
fn main() {
    use drag_ring::look::{Motion, Painter, Scene};
    use drag_ring::{Part, Say};
    let to = std::path::PathBuf::from(std::env::args_os().nth(1).expect("a folder"));
    let part = |(name, note, way): &(&str, &str, u16)| Part {
        id: 0,
        name: (*name).into(),
        note: (*note).into(),
        way: *way,
    };
    let four = [
        ("JPG", "", 0),
        ("PNG", "", 90),
        ("PDF", "合成 1 份", 180),
        ("PDF", "各 1 份", 270),
    ];
    let pdf = [
        ("JPG", "每页 1 张", 0),
        ("PNG", "每页 1 张", 90),
        ("PDF", "拆成单页", 270),
    ];
    let six = [
        ("JPG", "", 0),
        ("WebP", "", 45),
        ("PNG", "", 90),
        ("PDF", "合成 1 份", 180),
        ("PDF", "各 1 份", 270),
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
        ("MP3", "只留声音", 180),
        ("WebM", "", 270),
    ];
    let word = [
        ("MD", "Markdown", 0),
        ("HTML", "网页", 90),
        ("TXT", "", 180),
    ];
    let notes = [("Word", "", 0), ("HTML", "网页", 90), ("TXT", "", 180)];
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
            Some(going(Some((5, 12)), 5.0 / 12.0, "转成 JPG")),
        ),
        (&four, 1, Some(0), Some(going(None, 0.0, "转成 JPG"))),
        (&four, 1, Some(0), Some(done("已转成 JPG", "打开文件夹"))),
        (
            &four,
            1,
            Some(0),
            Some(failed("PDF 有密码", "先去掉密码再转")),
        ),
        (
            &four,
            1,
            Some(0),
            Some(failed("没有转成", "这台电脑还不能解码 HEIC")),
        ),
        (&film, 1, Some(0), None),
        (&film, 1, None, None),
        (&film, 1, Some(0), Some(going(None, 0.37, "转成 MP4"))),
        (
            &film,
            1,
            Some(0),
            Some(Say::Ask {
                what: "还缺 FFmpeg".into(),
                then: "点这里下载 37 MB".into(),
            }),
        ),
        (&word, 1, Some(0), None),
        (&notes, 1, Some(0), None),
    ];
    let mut painter = Painter::default();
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
                let map = painter.paint(&scene).unwrap();
                let name = format!("{scale}-{}-{n:02}.png", if dark { "dark" } else { "light" });
                let file = std::fs::File::create(to.join(name)).unwrap();
                let mut png = png::Encoder::new(file, map.width(), map.height());
                png.set_color(png::ColorType::Rgba);
                let dots = map.pixels().iter().map(|d| d.demultiply());
                let dots: Vec<u8> = dots
                    .flat_map(|d| [d.red(), d.green(), d.blue(), d.alpha()])
                    .collect();
                png.write_header().unwrap().write_image_data(&dots).unwrap();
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

#[cfg(not(windows))]
fn main() {}
