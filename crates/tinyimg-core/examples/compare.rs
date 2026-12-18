//! The comparison in the pull request: every picture in `testdata/` through each setting, with size, time and
//! signal-to-noise ratio. Run it in release mode or the times mean nothing:
//!
//!     cargo run -p tinyimg-core --release --example compare

use std::path::Path;
use std::time::Instant;

use tinyimg_core::{compress, decode, Effort, Format, Image, Mode, Options, Outcome};

fn psnr(a: &Image, b: &Image) -> f64 {
    let mse: f64 = a.rgba.iter().zip(&b.rgba).map(|(&x, &y)| (f64::from(x) - f64::from(y)).powi(2)).sum::<f64>() / a.rgba.len() as f64;
    if mse == 0.0 {
        99.0
    } else {
        10.0 * (255.0f64 * 255.0 / mse).log10()
    }
}

fn row(name: &str, setting: &str, input: &[u8], original: &Image, options: &Options) {
    let t = Instant::now();
    let out = compress(input, options).expect(name);
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    match out {
        Outcome::Shrunk { bytes, lossless, .. } => {
            let back = decode(&bytes).unwrap().image;
            let saved = 100.0 - bytes.len() as f64 * 100.0 / input.len() as f64;
            println!("| {name} | {setting} | {} | {} | {saved:.0}% | {ms:.0} ms | {} |", input.len(), bytes.len(), if lossless { "lossless".to_string() } else { format!("{:.1} dB", psnr(original, &back)) });
        }
        Outcome::AlreadySmall { .. } => println!("| {name} | {setting} | {} | (kept) | 0% | {ms:.0} ms | |", input.len()),
    }
}

fn main() {
    let dir = std::env::args().nth(1).map(std::path::PathBuf::from).unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata"));
    println!("| picture | setting | in | out | saved | time | pixels |");
    println!("| --- | --- | --- | --- | --- | --- | --- |");
    for name in ["photo.jpg", "screenshot.png", "icon.png", "gradient.png", "photo.webp"] {
        let input = std::fs::read(dir.join(name)).unwrap();
        let decoded = decode(&input).unwrap();
        let original = &decoded.image;
        match decoded.format {
            Format::Png if std::env::var_os("TINYIMG_FILTERS").is_some() => {
                for (what, size, ms) in tinyimg_core::png_candidates(original, Effort::Smallest) {
                    println!("| {name} | filter {what} | {} | {size} | {:.0}% | {ms} ms | lossless |", input.len(), 100.0 - size as f64 * 100.0 / input.len() as f64);
                }
            }
            Format::Png => {
                row(name, "lossless", &input, original, &Options { mode: Mode::Lossless, ..Options::default() });
                row(name, "lossless, smallest", &input, original, &Options { mode: Mode::Lossless, effort: Effort::Smallest, ..Options::default() });
                row(name, "lossy", &input, original, &Options::default());
                row(name, "lossy, smallest", &input, original, &Options { effort: Effort::Smallest, ..Options::default() });
                if original.colours(256).is_none() {
                    for dither in [0.0, 0.25, 0.5, 0.75, 1.0] {
                        let t = Instant::now();
                        let q = tinyimg_core::quantize(original, dither);
                        let expanded = Image::new(q.width, q.height, q.indices.iter().flat_map(|&i| q.palette[i as usize]).collect()).unwrap();
                        let bytes = tinyimg_core::encode_palette(&q, Effort::Normal);
                        let ms = t.elapsed().as_secs_f64() * 1000.0;
                        if let Ok(out) = std::env::var("TINYIMG_OUT") {
                            std::fs::write(Path::new(&out).join(format!("{name}-dither{dither}.png")), &bytes).unwrap();
                        }
                        println!("| {name} | dither {dither} | {} | {} | {:.0}% | {ms:.0} ms | {:.1} dB |", input.len(), bytes.len(), 100.0 - bytes.len() as f64 * 100.0 / input.len() as f64, psnr(original, &expanded));
                    }
                }
            }
            Format::Jpeg => {
                for quality in [70, 80, 90] {
                    row(name, &format!("quality {quality}"), &input, original, &Options { quality, ..Options::default() });
                }
            }
            Format::WebP => row(name, "lossless", &input, original, &Options::default()),
        }
    }
}
