//! Writes pictures of the ring into the folder it is given.

#[cfg(windows)]
fn main() {
    use drag_ring::look::{pill, ring, Colours};
    use drag_ring::Say;
    let to = std::path::PathBuf::from(std::env::args_os().nth(1).expect("a folder"));
    let save = |name: &str, map: drag_ring::look::Pixmap| {
        let file = std::fs::File::create(to.join(name)).unwrap();
        let mut png = png::Encoder::new(file, map.width(), map.height());
        png.set_color(png::ColorType::Rgba);
        let dots = map.pixels().iter().map(|d| d.demultiply());
        let dots: Vec<u8> = dots
            .flat_map(|d| [d.red(), d.green(), d.blue(), d.alpha()])
            .collect();
        png.write_header().unwrap().write_image_data(&dots).unwrap();
    };
    for (theme, dark) in [("light", false), ("dark", true)] {
        let colours = Colours::of(dark);
        let rings: [(&str, &[&str], Option<usize>, &str); 4] = [
            ("one", &["JPG", "PNG", "PDF"], Some(0), "照片.heic"),
            (
                "many",
                &["JPG", "PNG", "PDF", "合成 PDF"],
                Some(3),
                "12 个文件",
            ),
            ("pdf", &["JPG", "PNG", "拆成单页"], None, "1 个文件"),
            ("mixed", &["JPG", "PNG", "合成 PDF"], Some(1), "3 个文件"),
        ];
        for (name, labels, chosen, middle) in rings {
            let map = ring(labels, chosen, middle, colours, 2.0).unwrap();
            save(&format!("{theme}-{name}.png"), map);
        }
        let says = [
            Say::Going(0.4, "正在转换 5 / 12".into()),
            Say::Done("已转成 JPG，点这里查看".into()),
            Say::Failed("2 个没有转成，打开面板查看".into()),
        ];
        for (n, say) in says.iter().enumerate() {
            save(
                &format!("{theme}-say{n}.png"),
                pill(say, colours, 2.0).unwrap(),
            );
        }
    }
    let start = std::time::Instant::now();
    for _ in 0..50 {
        ring(
            &["JPG", "PNG", "PDF", "合成 PDF"],
            Some(1),
            "3 个文件",
            Colours::of(false),
            1.4,
        );
    }
    println!("{:?} for one", start.elapsed() / 50);
}

#[cfg(not(windows))]
fn main() {}
