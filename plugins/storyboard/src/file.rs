//! A board as a file: a zip with `board.json`, the reference pictures and the sounds. Marks are lists of whole numbers there, tenths of a
//! unit and thousandths of the pressure.

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::io::{Cursor, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, RgbaImage};
use lang::{tr, trf};
use serde_json::{json, Value};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::board::{
    Board, Depth, Dot, Layer, Layout, Light, Mark, Note, Picture, Reference, Rub, Shot, Stroke,
    FIRST, LONGEST as LONGEST_SHOT, RATIOS, SHOTS, SIZES, WAYS,
};
use crate::marks;
use crate::noise;
use crate::sound::{self, Cue, Sound, Source, Tag, Till};

/// How the files end.
pub const END: &str = "ftboard";
/// Files of a later version say a higher number, and are not opened, for what is new in them would be lost.
/// Those of the first one have no time and no text, and those of the second no light, nothing that was moved with what was
/// erased, no names and no sounds. They are read as if there were none.
const VERSION: u64 = 4;
/// The most that is read of a file, of `board.json` in it, and of one picture.
const LARGEST: u64 = 1 << 30;
const LARGEST_JSON: u64 = 256 << 20;
pub const LARGEST_PICTURE: u64 = 64 << 20;
pub const LARGEST_SOUND: u64 = 80 << 20;
/// No shot has more noises that begin in it.
pub const NOISES: usize = 50;
/// A reference with a longer side is made smaller: no picture on a page is that large.
const LONGEST: u32 = 1920;

/// The most that the references and sounds of a board have together, so that it can be saved with all else that is in it.
const THINGS: usize = 768 << 20;
/// A PNG larger than this is a photo, and is kept as a JPEG if nothing shines through.
const PHOTO: usize = 1 << 20;

/// The bytes of the file. What could not be opened again is not saved as if all were well.
pub fn pack(board: &Board) -> Result<Vec<u8>, String> {
    pack_within(board, LARGEST_JSON, LARGEST)
}

fn pack_within(board: &Board, most_json: u64, most: u64) -> Result<Vec<u8>, String> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let mut pictures: Vec<(*const Reference, String)> = Vec::new();
    let small = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    // They are small already.
    let plain = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let no = |e: &dyn std::fmt::Display| trf!("分镜存不起来：{e}", "Couldn’t save the board: {e}");
    let mut about = Vec::new();
    let sounds = board.sounds();
    for (n, sound) in sounds.iter().enumerate() {
        let mut value = json!({ "name": sound.name, "seconds": thousandth(sound.seconds()) });
        if let Source::File { end, bytes } = &sound.from {
            let name = format!("sounds/{}.{end}", n + 1);
            zip.start_file(&name, plain).map_err(|e| no(&e))?;
            zip.write_all(bytes).map_err(|e| no(&e))?;
            value["file"] = name.into();
            if sound.heard {
                value["heard"] = true.into();
            }
        }
        about.push(value);
    }
    let cue = |cue: &Cue| {
        json!({
            "sound": sounds.iter().position(|s| Arc::ptr_eq(s, &cue.sound)),
            "at": thousandth(cue.at),
            "long": thousandth(cue.long),
            "till": match cue.till {
                Till::Long => Value::Null,
                Till::Shot(id) => id.into(),
                Till::End => "end".into(),
            },
            "skip": thousandth(cue.skip),
            "loud": thousandth(cue.loud),
            "off": cue.off,
            "ducks": cue.ducks,
        })
    };
    let mut shots = Vec::new();
    for shot in &board.shots[..board.used()] {
        let mut both = Vec::new();
        for picture in [&shot.first, &shot.last] {
            let mut value =
                json!({ "marks": picture.marks.iter().map(|m| mark(m)).collect::<Vec<_>>() });
            if let Some(reference) = &picture.reference {
                let at = Arc::as_ptr(reference);
                let name = match pictures.iter().find(|p| p.0 == at) {
                    Some((_, name)) => name.clone(),
                    None => {
                        let png = reference.bytes.starts_with(b"\x89PNG");
                        let end = if png { "png" } else { "jpg" };
                        let name = format!("pictures/{}.{end}", pictures.len() + 1);
                        zip.start_file(&name, plain).map_err(|e| no(&e))?;
                        zip.write_all(&reference.bytes).map_err(|e| no(&e))?;
                        pictures.push((at, name.clone()));
                        name
                    }
                };
                value["reference"] = name.into();
                value["opacity"] = picture.opacity.into();
            }
            both.push(value);
        }
        let last = both.pop();
        shots.push(json!({
            "size": shot.size, "move": shot.way, "time": shot.time, "act": shot.act, "say": shot.say,
            "plain": shot.plain, "first": both.pop(), "last": last, "id": shot.id,
            "line": shot.line.as_ref().map(&cue),
            "noises": shot.noises.iter().map(&cue).collect::<Vec<_>>(),
        }));
    }
    let layout = Layout::ALL.iter().find(|l| l.0 == board.layout);
    let all = json!({
        "version": VERSION,
        "layout": layout.map(|l| l.1),
        "ratio": RATIOS[board.ratio].0,
        "film": board.film,
        "scene": board.scene,
        "before": board.before,
        "sounds": about,
        "music": board.music.as_ref().map(&cue),
        "shots": shots,
    });
    zip.start_file("board.json", small).map_err(|e| no(&e))?;
    let json = all.to_string();
    zip.write_all(json.as_bytes()).map_err(|e| no(&e))?;
    let bytes = zip.finish().map_err(|e| no(&e))?.into_inner();
    if json.len() as u64 > most_json || bytes.len() as u64 > most {
        return Err(
            tr!("这个分镜太大了，没有存下来。请拿掉几张参考图或几个声音，或分成两个分镜", "This board is too large and wasn’t saved. Remove some reference images or sounds, or split it into two boards.").into(),
        );
    }
    Ok(bytes)
}

/// Whether there is room for one more reference or sound, which has so many bytes.
pub fn has_room(board: &Board, more: usize) -> bool {
    let shots = board.shots.iter().flat_map(|s| [&s.first, &s.last]);
    let mut all: Vec<_> = shots.filter_map(|p| p.reference.as_ref()).collect();
    all.sort_by_key(|r| Arc::as_ptr(r));
    all.dedup_by_key(|r| Arc::as_ptr(r));
    let size: usize = all.iter().map(|r| r.bytes.len()).sum();
    let sounds = board.sounds();
    let sounds = sounds.iter().map(|s| match &s.from {
        Source::Made => 0,
        Source::File { bytes, .. } => bytes.len(),
    });
    size + sounds.sum::<usize>() + more <= THINGS
}

fn thousandth(v: f32) -> f64 {
    (f64::from(v) * 1000.).round() / 1000.
}

fn tenth(v: f32) -> i64 {
    (v * 10.).round() as i64
}

fn numbers(dots: &[Dot]) -> Vec<i64> {
    let three = |d: &Dot| [tenth(d.x), tenth(d.y), (d.p * 1000.).round() as i64];
    dots.iter().flat_map(three).collect()
}

fn called(layer: Layer) -> &'static str {
    match layer {
        Layer::Draft => "draft",
        Layer::Ink => "ink",
    }
}

const DEPTHS: [(Depth, &str); 3] = [
    (Depth::Front, "front"),
    (Depth::Side, "side"),
    (Depth::Back, "back"),
];

fn rub(rub: &Rub) -> Value {
    match rub {
        Rub::Line(width, dots) => {
            json!({ "kind": "line", "width": tenth(*width), "dots": numbers(dots) })
        }
        Rub::Inside(dots) => json!({ "kind": "inside", "dots": numbers(dots) }),
        Rub::Outside(dots) => json!({ "kind": "outside", "dots": numbers(dots) }),
    }
}

fn mark(mark: &Mark) -> Value {
    match mark {
        Mark::Stroke(s) => {
            let mut value = json!({
                "kind": if s.erase { "erase" } else { "pen" },
                "layer": called(s.layer),
                "color": format!("{:06x}", s.color),
                "width": tenth(s.width),
                "dots": numbers(&s.dots),
            });
            if !s.rubs.is_empty() {
                value["rubs"] = s.rubs.iter().map(rub).collect();
            }
            value
        }
        Mark::Light(light) => json!({
            "kind": "light",
            "depth": DEPTHS.iter().find(|d| d.0 == light.depth).map(|d| d.1),
            "on": light.on,
            "dots": numbers(&[light.sun, light.to]),
        }),
        Mark::Camera(a, b) => json!({ "kind": "camera", "dots": numbers(&[*a, *b]) }),
        Mark::Subject(dots) => json!({ "kind": "subject", "dots": numbers(dots) }),
        Mark::Frame(a, b) => json!({ "kind": "frame", "dots": numbers(&[*a, *b]) }),
        Mark::Words(note) => json!({
            "kind": "text",
            "text": note.text,
            "color": format!("{:06x}", note.color),
            "size": tenth(note.size),
            "dots": numbers(&[note.at]),
        }),
    }
}

/// The board in a file, or why there is none.
pub fn unpack(bytes: &[u8]) -> Result<Board, String> {
    let broken = || {
        tr!(
            "这个文件坏了，或者不是分镜文件",
            "This file is damaged or isn’t a storyboard"
        )
        .to_string()
    };
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(|_| broken())?;
    let json = entry(&mut zip, "board.json", LARGEST_JSON).ok_or_else(broken)?;
    let all: Value = serde_json::from_slice(&json).map_err(|_| broken())?;
    match all["version"].as_u64() {
        Some(1..=VERSION) => {}
        Some(later) if later > VERSION => {
            return Err(tr!(
                "这个分镜是更新的版本画的，请先更新插件",
                "This board was made with a newer version. Update the extension first."
            )
            .into());
        }
        _ => return Err(broken()),
    }
    let layout = all["layout"].as_str();
    let layout = Layout::ALL.iter().find(|l| Some(l.1) == layout);
    let ratio = all["ratio"].as_str();
    let named = |what: &str| all[what].as_str().unwrap_or_default().to_string();
    let before = all["before"].as_u64().unwrap_or_default();
    let mut board = Board {
        shots: Vec::new(),
        film: named("film"),
        scene: named("scene"),
        before: before.min(FIRST as u64 - 1) as usize,
        layout: layout.ok_or_else(broken)?.0,
        ratio: RATIOS
            .iter()
            .position(|r| Some(r.0) == ratio)
            .ok_or_else(broken)?,
        music: None,
    };
    let mut sounds = Vec::new();
    let mut files = HashSet::new();
    for value in all["sounds"].as_array().into_iter().flatten() {
        // Each file is one sound, or there would be more in memory than can be saved.
        if value["file"].as_str().is_some_and(|f| !files.insert(f)) {
            return Err(broken());
        }
        sounds.push(Arc::new(unsound(&mut zip, value).ok_or_else(broken)?));
    }
    // None is no sound, and one that cannot be read breaks the file.
    let cue = |value: &Value| match value {
        Value::Null => Ok(None),
        value => uncue(&sounds, value).map(Some).ok_or_else(broken),
    };
    board.music = cue(&all["music"])?;
    let shots = all["shots"].as_array().ok_or_else(broken)?;
    if shots.len() > SHOTS {
        return Err(broken());
    }
    let mut pictures: Vec<(String, Arc<Reference>)> = Vec::new();
    let mut ids = HashSet::new();
    for shot in shots {
        let one = |from: &[&'static str], what: &Value| {
            let found = from.iter().find(|w| Some(**w) == what.as_str());
            found.copied().unwrap_or_default()
        };
        let mut picture = |value: &Value| -> Option<Arc<Picture>> {
            let mut picture = Picture::default();
            for mark in value["marks"].as_array()? {
                if mark["kind"] == "cut" {
                    cut(&mut picture, mark)?;
                } else {
                    picture.marks.push(Arc::new(unmark(mark)?));
                }
            }
            if let Some(name) = value["reference"].as_str() {
                let known = pictures.iter().find(|p| p.0 == name).map(|p| p.1.clone());
                let reference = match known {
                    Some(known) => known,
                    None => {
                        let bytes = entry(&mut zip, name, LARGEST_PICTURE)?;
                        let (width, height) = measure(&bytes)?;
                        let made = Arc::new(Reference {
                            bytes,
                            width,
                            height,
                        });
                        pictures.push((name.into(), made.clone()));
                        made
                    }
                };
                picture.reference = Some(reference);
                picture.opacity = value["opacity"].as_u64()?.min(100) as u8;
            }
            Some(Arc::new(picture))
        };
        let text = |what: &Value| what.as_str().unwrap_or_default().to_string();
        let time = shot["time"].as_u64().unwrap_or_default();
        let id = shot["id"].as_u64().and_then(|id| u32::try_from(id).ok());
        // No two shots are known by the same one.
        let id = id.filter(|id| ids.insert(*id)).unwrap_or(0);
        let noises = shot["noises"].as_array().map_or(&[][..], |all| all);
        if noises.len() > NOISES {
            return Err(broken());
        }
        let noises: Result<Vec<_>, _> = noises.iter().map(cue).collect();
        board.shots.push(Arc::new(Shot {
            size: one(&SIZES, &shot["size"]),
            way: one(&WAYS, &shot["move"]),
            time: time.min(LONGEST_SHOT.into()) as u32,
            act: text(&shot["act"]),
            say: text(&shot["say"]),
            plain: shot["plain"].as_bool().unwrap_or_default(),
            first: picture(&shot["first"]).ok_or_else(broken)?,
            last: picture(&shot["last"]).ok_or_else(broken)?,
            line: cue(&shot["line"])?,
            noises: noises?.into_iter().flatten().collect(),
            id,
        }));
    }
    // It could be opened, but never saved again.
    if !has_room(&board, 0) {
        return Err(broken());
    }
    Ok(board)
}

/// It is not read yet, for that takes a while.
fn unsound(zip: &mut ZipArchive<Cursor<&[u8]>>, value: &Value) -> Option<Sound> {
    let name = value["name"].as_str()?;
    let from = match value["file"].as_str() {
        None => {
            noise::ALL.contains(&name).then_some(())?;
            Source::Made
        }
        Some(file) => {
            let end = file.rsplit_once('.')?.1;
            let plain = |c: char| c.is_ascii_alphanumeric();
            (end.len() <= 5 && end.chars().all(plain)).then_some(())?;
            Source::File {
                end: end.into(),
                bytes: entry(zip, file, LARGEST_SOUND)?,
            }
        }
    };
    let seconds = number(&value["seconds"], sound::LONGEST as f32)?;
    let heard = value["heard"] == true && from != Source::Made;
    let mut sound = Sound::unread(name.into(), from, seconds);
    sound.heard = heard;
    Some(sound)
}

/// From 0 to `most`.
fn number(value: &Value, most: f32) -> Option<f32> {
    Some((value.as_f64()? as f32).clamp(0., most))
}

fn uncue(sounds: &[Arc<Sound>], value: &Value) -> Option<Cue> {
    const DAY: f32 = 86400.;
    Some(Cue {
        sound: sounds.get(value["sound"].as_u64()? as usize)?.clone(),
        at: number(&value["at"], DAY)?,
        long: number(&value["long"], DAY)?,
        till: match &value["till"] {
            Value::Null => Till::Long,
            Value::String(end) if end == "end" => Till::End,
            id => Till::Shot(u32::try_from(id.as_u64()?).ok()?),
        },
        skip: number(&value["skip"], DAY)?,
        loud: number(&value["loud"], 1.)?,
        off: value["off"].as_bool()?,
        ducks: value["ducks"].as_bool()?,
        tag: Tag::fresh(),
    })
}

fn entry(zip: &mut ZipArchive<Cursor<&[u8]>>, name: &str, most: u64) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let file = zip.by_name(name).ok()?;
    file.take(most + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= most).then_some(bytes)
}

/// Far outside of any picture nothing is seen, and numbers without end would break the drawing.
fn place(v: &Value) -> Option<f32> {
    Some((v.as_f64()? / 10.).clamp(-9999., 9999.) as f32)
}

/// The dots of a mark, of which there is one at least.
fn dots(value: &Value) -> Option<Vec<Dot>> {
    let numbers = value["dots"].as_array()?;
    let (three, []) = numbers.as_chunks::<3>() else {
        return None;
    };
    let dots = three.iter().map(|[x, y, p]| {
        Some(Dot {
            x: place(x)?,
            y: place(y)?,
            p: (p.as_f64()? / 1000.).clamp(0., 1.) as f32,
        })
    });
    dots.collect::<Option<Vec<_>>>().filter(|d| !d.is_empty())
}

fn unrub(value: &Value) -> Option<Rub> {
    let dots = dots(value)?;
    Some(match value["kind"].as_str()? {
        "line" => Rub::Line(place(&value["width"])?.clamp(0.1, 5000.), dots),
        "inside" => Rub::Inside(dots.into()),
        "outside" => Rub::Outside(dots.into()),
        _ => return None,
    })
}

/// An early version cut an area out of a whole layer. Now each stroke knows by itself what it has lost.
fn cut(picture: &mut Picture, value: &Value) -> Option<()> {
    let (layer, dots) = (layer(value)?, dots(value)?);
    let line = Mark::Subject(dots.clone());
    let (cut, area): (_, Arc<[Dot]>) = (marks::area(&line, |_| 0.), dots.into());
    for mark in &mut picture.marks {
        let a = marks::area(mark, |_| 0.);
        let apart = a.x > cut.x + cut.w || cut.x > a.x + a.w;
        let apart = apart || a.y > cut.y + cut.h || cut.y > a.y + a.h;
        if mark.layer() == Some(layer) && !mark.takes() && !apart {
            if let Mark::Stroke(stroke) = Arc::make_mut(mark) {
                stroke.rubs.push(Rub::Inside(area.clone()));
            }
        }
    }
    Some(())
}

fn layer(value: &Value) -> Option<Layer> {
    match value["layer"].as_str()? {
        "draft" => Some(Layer::Draft),
        "ink" => Some(Layer::Ink),
        _ => None,
    }
}

fn unmark(value: &Value) -> Option<Mark> {
    let dots = dots(value)?;
    let first = *dots.first()?;
    let color = |v: &Value| Some(u32::from_str_radix(v.as_str()?, 16).ok()? & 0xffffff);
    let two = || (dots.len() == 2).then(|| (first, dots[1]));
    Some(match value["kind"].as_str()? {
        kind @ ("pen" | "erase") => Mark::Stroke(Stroke {
            layer: layer(value)?,
            erase: kind == "erase",
            color: color(&value["color"])?,
            width: place(&value["width"])?.clamp(0.1, 5000.),
            dots,
            rubs: match value["rubs"].as_array() {
                Some(rubs) => rubs.iter().map(unrub).collect::<Option<_>>()?,
                None => Vec::new(),
            },
        }),
        "light" => {
            let (sun, to) = two()?;
            let depth = value["depth"].as_str()?;
            Mark::Light(Light {
                sun,
                to,
                depth: DEPTHS.iter().find(|d| d.1 == depth)?.0,
                on: value["on"].as_bool()?,
            })
        }
        "camera" => two().map(|(a, b)| Mark::Camera(a, b))?,
        "subject" => Mark::Subject(dots),
        "frame" => two().map(|(a, b)| Mark::Frame(a, b))?,
        "text" => Mark::Words(Note {
            at: first,
            text: value["text"].as_str()?.into(),
            size: place(&value["size"])?.clamp(1., 5000.),
            color: color(&value["color"])?,
        }),
        _ => return None,
    })
}

fn reader(bytes: &[u8]) -> Option<ImageReader<Cursor<&[u8]>>> {
    let mut reader = ImageReader::new(Cursor::new(bytes));
    let mut limits = Limits::default();
    limits.max_alloc = Some(512 << 20);
    reader.limits(limits);
    reader.with_guessed_format().ok()
}

fn measure(bytes: &[u8]) -> Option<(u32, u32)> {
    reader(bytes)?.into_dimensions().ok()
}

/// The pixels of a reference.
pub fn decode(bytes: &[u8]) -> Result<RgbaImage, String> {
    let image = reader(bytes).and_then(|r| r.decode().ok());
    Ok(image
        .ok_or(tr!("这张图片读不出来", "Couldn’t read this image"))?
        .into_rgba8())
}

/// A reference from the bytes of any picture: upright, and not larger than it is seen.
pub fn reference(bytes: Vec<u8>) -> Result<Reference, String> {
    let read = || {
        let reader = reader(&bytes)?;
        let kind = reader.format()?;
        let mut decoder = reader.into_decoder().ok()?;
        let way = decoder.orientation().unwrap_or(Orientation::NoTransforms);
        let mut image = DynamicImage::from_decoder(decoder).ok()?;
        image.apply_orientation(way);
        Some((kind, way != Orientation::NoTransforms, image))
    };
    let (kind, turned, mut image) =
        read().ok_or(tr!("这张图片读不出来", "Couldn’t read this image"))?;
    let large = image.width().max(image.height()) > LONGEST;
    if large {
        image = image.thumbnail(LONGEST, LONGEST);
    }
    let (width, height) = (image.width(), image.height());
    let opaque = !image.color().has_alpha() || image.to_rgba8().pixels().all(|p| p.0[3] == 255);
    let small = match kind {
        ImageFormat::Jpeg => true,
        ImageFormat::Png => !opaque || bytes.len() <= PHOTO,
        _ => false,
    };
    if small && !large && !turned {
        return Ok(Reference {
            bytes,
            width,
            height,
        });
    }
    let mut out = Cursor::new(Vec::new());
    let done = if !opaque {
        image.write_to(&mut out, ImageFormat::Png)
    } else {
        let coder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90);
        image.to_rgb8().write_with_encoder(coder)
    };
    done.map_err(|e| trf!("这张图片放不进来：{e}", "Couldn’t add this image: {e}"))?;
    Ok(Reference {
        bytes: out.into_inner(),
        width,
        height,
    })
}

/// When a file was written and how long it is: another program's change is seen by it.
pub type Seen = Option<(SystemTime, u64)>;

pub fn seen(path: &Path) -> Seen {
    let meta = fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// The bytes of a file that is no larger than `most`.
pub fn read(path: &Path, most: u64) -> Result<Vec<u8>, String> {
    let no = |e: std::io::Error| trf!("文件读不出来：{e}", "Couldn’t read the file: {e}");
    let mut bytes = Vec::new();
    let file = fs::File::open(path).map_err(no)?;
    file.take(most + 1).read_to_end(&mut bytes).map_err(no)?;
    if bytes.len() as u64 > most {
        return Err(trf!(
            "文件太大了，最多 {} MB",
            "The file is too large. The limit is {} MB.",
            most >> 20
        ));
    }
    Ok(bytes)
}

pub fn open(path: &Path) -> Result<Board, String> {
    unpack(&read(path, LARGEST)?)
}

/// Saves the board where it was. Where another program has written meanwhile, or the file cannot be written over, it goes
/// beside it under a name of its own. Gives where it is now.
pub fn save(board: &Board, path: &Path, before: Seen) -> Result<(PathBuf, Seen), String> {
    let bytes = pack(board)?;
    let no = |e: std::io::Error| trf!("分镜没有存下来：{e}", "Couldn’t save the board: {e}");
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(no)?;
    }
    let mut path = path.to_path_buf();
    // Also one that is there although this board has never been written is somebody's.
    if path.exists() && seen(&path) != before {
        path = free(&path);
    }
    if let Err(e) = write(&path, &bytes) {
        // It may be read-only, or another program may hold it.
        if !path.exists() {
            return Err(no(e));
        }
        path = free(&path);
        write(&path, &bytes).map_err(|_| no(e))?;
    }
    let now = seen(&path);
    Ok((path, now))
}

/// The name, or the first with a number that nobody has.
pub fn free(path: &Path) -> PathBuf {
    let (stem, end) = (path.file_stem(), path.extension());
    let name = |n: u32| {
        let mut name = OsString::from(stem.unwrap_or_default());
        if n > 1 {
            name.push(format!(" ({n})"));
        }
        if let Some(end) = end {
            name.push(".");
            name.push(end);
        }
        path.with_file_name(name)
    };
    let mut all = (1..).map(name);
    all.find(|p| !p.exists()).unwrap_or_else(|| path.into())
}

/// Writes beside the file, reads that back and swaps the two, so a crash leaves the old file or the new one.
pub fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let (mut file, temp) = beside(path)?;
    let done = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        if fs::read(&temp)? != bytes {
            return Err(std::io::Error::other(tr!(
                "读回来的内容不一样",
                "What was read back is different"
            )));
        }
        swap(&temp, path)
    })();
    if done.is_err() {
        let _ = fs::remove_file(&temp);
    }
    done
}

/// A new file next to `path`. One that is there already is somebody's.
fn beside(path: &Path) -> std::io::Result<(fs::File, PathBuf)> {
    let mut n = 0;
    loop {
        let mut name = OsString::from(path.file_name().unwrap_or_default());
        name.push(format!(".{}-{n}.tmp", std::process::id()));
        let temp = path.with_file_name(name);
        match fs::File::create_new(&temp) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists && n < 100 => n += 1,
            made => return Ok((made?, temp)),
        }
    }
}

/// `temp` becomes `path`, which keeps who may read it.
#[cfg(windows)]
#[allow(unsafe_code)]
fn swap(temp: &Path, path: &Path) -> std::io::Result<()> {
    use windows::core::HSTRING;
    use windows::Win32::Storage::FileSystem::{ReplaceFileW, REPLACEFILE_IGNORE_MERGE_ERRORS};
    if path.exists() {
        let (to, from) = (HSTRING::from(path), HSTRING::from(temp));
        // SAFETY: both are paths that end in a zero, and nothing else is given.
        let done = unsafe {
            ReplaceFileW(
                &to,
                &from,
                None,
                REPLACEFILE_IGNORE_MERGE_ERRORS,
                None,
                None,
            )
        };
        if done.is_ok() {
            return Ok(());
        }
        // Some network drives do not know how.
        if !temp.exists() {
            return Err(std::io::Error::from(done.unwrap_err()));
        }
    }
    fs::rename(temp, path)
}

#[cfg(not(windows))]
fn swap(temp: &Path, path: &Path) -> std::io::Result<()> {
    fs::rename(temp, path)
}

/// The boards in a folder, the one that was written last first.
pub fn list(folder: &Path) -> Vec<PathBuf> {
    let all = fs::read_dir(folder).into_iter().flatten().flatten();
    let all = all.filter_map(|e| {
        let path = e.path();
        let ours = path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case(END));
        let meta = e.metadata().ok().filter(|m| ours && m.is_file())?;
        Some((meta.modified().ok()?, path))
    });
    let mut all: Vec<_> = all.collect();
    all.sort_by(|a, b| b.cmp(a));
    all.into_iter().map(|a| a.1).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::board::Slot;
    use crate::export::tests::sample;

    pub struct Folder(pub PathBuf);

    impl Folder {
        pub fn new(name: &str) -> Folder {
            let folder = format!("ft-storyboard-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(folder);
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            Folder(folder)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    pub fn png(w: u32, h: u32) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        let image = RgbaImage::from_fn(w, h, |x, y| image::Rgba([x as u8, y as u8, 90, 255]));
        image.write_to(&mut out, ImageFormat::Png).unwrap();
        out.into_inner()
    }

    fn full() -> Board {
        let mut board = sample();
        (board.layout, board.ratio) = (Layout::Pairs, 3);
        let picture = Arc::new(reference(png(40, 30)).unwrap());
        for last in [false, true] {
            let to = board.picture_mut(Slot { shot: 3, last });
            to.reference = Some(picture.clone());
            to.opacity = 25;
        }
        let shot = board.shot_mut(2);
        (shot.time, shot.act, shot.say) = (25, "她推开门\n「走」".into(), "雨声".into());
        let note = Note {
            at: Dot {
                x: 20.5,
                y: -80.,
                p: 0.5,
            },
            text: "慢 \"推\"".into(),
            size: 40.,
            color: 0xd9372c,
        };
        let note = Arc::new(Mark::Words(note));
        let dots = |n: i32| {
            (0..n)
                .map(|x| Dot {
                    x: x as f32 * 9.,
                    y: 0.5,
                    p: 0.5,
                })
                .collect()
        };
        let light = Light {
            sun: Dot {
                x: 120.,
                y: -80.,
                p: 0.5,
            },
            to: Dot {
                x: 500.,
                y: 4.,
                p: 0.5,
            },
            depth: Depth::Back,
            on: true,
        };
        let marks = &mut board.picture_mut(Slot::default()).marks;
        let line = Stroke {
            layer: Layer::Draft,
            erase: false,
            color: 0x1c1c1e,
            width: 6.,
            dots: dots(9),
            rubs: vec![
                Rub::Line(24., dots(3)),
                Rub::Inside(dots(4).into()),
                Rub::Outside(dots(5).into()),
            ],
        };
        marks.push(Arc::new(Mark::Stroke(line)));
        marks.extend([note, Arc::new(Mark::Light(light))]);
        (board.film, board.scene, board.before) = ("雨夜".into(), "3A".into(), 11);
        board.shot_mut(1).plain = true;
        let door = Arc::new(Sound::made("关门").unwrap());
        let said = Arc::new(Sound::heard("录音".into(), &[0.25; 4410]));
        let mut line = Cue::line(said.clone());
        (line.at, line.off) = (0.25, true);
        let mut noises = [0.5, 1.].map(|at| Cue::noise(door.clone(), at));
        (noises[0].long, noises[0].till) = (0.5, Till::Shot(board.id(3)));
        noises[1].long = 1.5;
        let shot = board.shot_mut(1);
        (shot.line, shot.noises) = (Some(line), noises.to_vec());
        board.music = Some(Cue {
            skip: 12.5,
            ..Cue::music(said)
        });
        board.shot_mut(9);
        board
    }

    #[test]
    fn a_board_comes_back_as_it_was() {
        let board = full();
        let bytes = pack(&board).unwrap();
        let mut back = unpack(&bytes).unwrap();
        // The blank ones at the end are gone, and a tenth of a unit is as fine as it gets.
        assert_eq!(back.shots.len(), 4);
        assert_eq!((back.layout, back.ratio), (board.layout, board.ratio));
        let about = |b: &Board| (b.film.clone(), b.scene.clone(), b.before);
        assert_eq!(about(&back), about(&board));
        assert!(back.shots[1].plain && !back.shots[2].plain);
        // Each sound is there once, and is read when it is wanted.
        assert_eq!(back.music, board.music);
        assert_eq!(back.sounds().len(), 2);
        assert!(back.shots[3].id != 0);
        for sound in back.sounds() {
            assert!(!sound.is_read());
            sound.read();
            assert!((sound.wave().seconds() - sound.seconds()).abs() < 0.001);
        }
        for (a, b) in board.shots.iter().zip(&back.shots) {
            assert_eq!((a.size, a.way), (b.size, b.way));
            assert_eq!((a.time, &a.act, &a.say), (b.time, &b.act, &b.say));
            assert_eq!((&a.line, &a.noises, a.id), (&b.line, &b.noises, b.id));
            for (a, b) in [(&a.first, &b.first), (&a.last, &b.last)] {
                assert_eq!((a.opacity, &a.reference), (b.opacity, &b.reference));
                assert_eq!(a.marks.len(), b.marks.len());
                for (a, b) in a.marks.iter().zip(&b.marks) {
                    assert_eq!(mark(a), mark(b));
                }
            }
        }
        let shared = |b: &Board| {
            let (one, two) = (&b.shots[3].first.reference, &b.shots[3].last.reference);
            Arc::ptr_eq(one.as_ref().unwrap(), two.as_ref().unwrap())
        };
        assert!(shared(&back));
        // Once more nothing is lost.
        let again = unpack(&pack(&back).unwrap()).unwrap();
        assert_eq!(again, back);
        back.shots.clear();
        assert_eq!(unpack(&pack(&back).unwrap()).unwrap(), back);
    }

    #[test]
    fn broken_files_and_those_of_a_later_version_are_not_opened() {
        let bytes = pack(&full()).unwrap();
        assert!(unpack(&bytes[..bytes.len() / 2]).is_err());
        assert!(unpack(b"").is_err());
        let with = |json: Value| {
            let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
            zip.start_file("board.json", SimpleFileOptions::default())
                .unwrap();
            serde_json::to_writer(&mut zip, &json).unwrap();
            unpack(&zip.finish().unwrap().into_inner())
        };
        let empty = json!({ "marks": [] });
        let good = json!({
            "version": 1, "layout": "grid", "ratio": "1:1",
            "shots": [{ "size": "近景", "move": "no such", "first": empty, "last": empty }],
        });
        // It is of the first version, that had no time and no text.
        let board = with(good.clone()).unwrap();
        assert_eq!((board.shot(0).size, board.shot(0).way), ("近景", ""));
        assert_eq!((board.shot(0).time, &*board.shot(0).act), (0, ""));
        let mut long = good.clone();
        long["shots"][0]["time"] = 1e9.into();
        assert_eq!(with(long.clone()).unwrap().shot(0).time, 0);
        long["shots"][0]["time"] = 1_000_000_000.into();
        assert_eq!(with(long).unwrap().shot(0).time, LONGEST_SHOT);
        let mut later = good.clone();
        later["version"] = (VERSION + 1).into();
        assert!(with(later).unwrap_err().contains("更新"));
        for dots in [json!([1, 2]), json!([]), json!(["a", 1, 1]), json!(3)] {
            let mut bad = good.clone();
            bad["shots"][0]["first"]["marks"] = json!([{ "kind": "subject", "dots": dots }]);
            assert!(with(bad).is_err());
        }
        let mut lost = good.clone();
        lost["shots"][0]["first"] = json!({ "marks": [], "reference": "x", "opacity": 5 });
        assert!(with(lost).is_err());
        let line = |layer: &str, kind: &str| {
            json!({
                "kind": kind, "layer": layer, "color": "000000", "width": 60,
                "dots": [0, 0, 500, 900, 0, 500],
            })
        };
        let mut cut = good.clone();
        cut["shots"][0]["first"]["marks"] = json!([
            line("ink", "pen"), line("ink", "erase"), line("draft", "pen"),
            { "kind": "pen", "layer": "ink", "color": "000000", "width": 60, "dots": [0, 5000, 500] },
            { "kind": "cut", "layer": "ink", "dots": [0, 0, 0, 9, 0, 0, 9, 9, 0] },
            line("ink", "pen"),
        ]);
        let cut = with(cut).unwrap();
        let marks = cut.shot(0).first.marks.iter();
        let rubs = marks.map(|m| match &**m {
            Mark::Stroke(s) => s.rubs.len(),
            _ => panic!("another mark"),
        });
        assert_eq!(rubs.collect::<Vec<_>>(), [1, 0, 0, 0, 0]);
        let mut sound = good.clone();
        sound["sounds"] = json!([{ "name": "雨声", "seconds": 4 }]);
        let cue = json!({ "sound": 0, "at": 1, "long": 2, "till": "end", "skip": 0, "loud": 9,
            "off": false, "ducks": false });
        sound["shots"][0]["noises"] = json!([cue]);
        let rain = with(sound.clone()).unwrap().shot(0).noises[0].clone();
        assert_eq!((rain.loud, rain.till), (1., Till::End));
        // More than there can be would be lost when it is saved again.
        let mut many = sound.clone();
        let cue = many["shots"][0]["noises"][0].clone();
        many["shots"][0]["noises"] = vec![cue.clone(); NOISES].into();
        assert!(with(many.clone()).is_ok());
        many["shots"][0]["noises"] = vec![cue; NOISES + 1].into();
        assert!(with(many).is_err());
        let mut twice = sound.clone();
        let shot = &mut twice["shots"][0];
        shot["id"] = 7.into();
        let shot = shot.clone();
        twice["shots"] = json!([shot, shot]);
        let twice = with(twice).unwrap();
        assert_eq!((twice.shot(0).id, twice.shot(1).id), (7, 0));
        for (what, value) in [
            ("sound", json!(1)),
            ("till", json!("x")),
            ("at", json!("x")),
        ] {
            let mut bad = sound.clone();
            bad["shots"][0]["noises"][0][what] = value;
            assert!(with(bad).is_err(), "{what}");
        }
        for bad in [
            json!({ "name": "no such", "seconds": 1 }),
            json!({ "name": "a", "seconds": 1, "file": "sounds/1.wav" }),
        ] {
            sound["sounds"][0] = bad;
            assert!(with(sound.clone()).is_err());
        }
        let mut far = good.clone();
        far["shots"][0]["first"]["marks"] = json!([{ "kind": "subject", "dots": [1e300, 0, 1] }]);
        let far = with(far).unwrap();
        let Mark::Subject(dots) = &*far.shot(0).first.marks[0] else {
            panic!("another mark");
        };
        assert_eq!(dots[0].x, 9999.);
    }

    #[test]
    fn a_change_by_another_program_is_not_written_over() {
        let folder = Folder::new("conflict");
        let path = folder.0.join("new").join("分镜.ftboard");
        let board = sample();
        let (at, first) = save(&board, &path, None).unwrap();
        assert_eq!(at, path);
        let (at, _) = save(&Board::default(), &path, first).unwrap();
        assert_eq!(at, path);
        fs::write(&path, "somebody's").unwrap();
        let (at, other) = save(&board, &path, first).unwrap();
        assert_eq!(at.file_name().unwrap(), "分镜 (2).ftboard");
        assert_eq!(fs::read(&path).unwrap(), b"somebody's");
        assert_eq!(open(&at).unwrap().used(), board.used());
        assert!(open(&path).is_err());
        // And from there it goes on.
        assert_eq!(save(&board, &at, other).unwrap().0, at);
        let left = fs::read_dir(path.parent().unwrap()).unwrap().count();
        assert_eq!(left, 2, "nothing that was in between is left");
        assert_eq!(list(path.parent().unwrap()).len(), 2);
    }

    #[test]
    fn a_file_that_cannot_be_written_over_is_left_and_another_is_made() {
        let folder = Folder::new("read-only");
        let path = folder.0.join("分镜.ftboard");
        let (_, seen) = save(&sample(), &path, None).unwrap();
        let old = fs::read(&path).unwrap();
        let lock = |on| {
            let mut may = fs::metadata(&path).unwrap().permissions();
            may.set_readonly(on);
            fs::set_permissions(&path, may).unwrap();
        };
        lock(true);
        let done = save(&full(), &path, seen);
        lock(false);
        let (at, _) = done.unwrap();
        assert_eq!(at.file_name().unwrap(), "分镜 (2).ftboard");
        assert_eq!(fs::read(&path).unwrap(), old);
        assert_eq!(open(&at).unwrap().used(), 4);
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 2);
    }

    #[test]
    fn what_could_not_be_opened_again_is_not_saved() {
        let board = full();
        let size = pack(&board).unwrap().len() as u64;
        assert!(pack_within(&board, LARGEST_JSON, size).is_ok());
        assert!(pack_within(&board, LARGEST_JSON, size - 1).is_err());
        assert!(pack_within(&board, 100, LARGEST).is_err());
        assert!(has_room(&board, 1000));
        assert!(!has_room(&board, THINGS));
    }

    #[test]
    fn a_photo_as_png_becomes_a_jpeg_unless_something_shines_through() {
        let noise = |alpha| {
            let mut n = 1u32;
            let image = RgbaImage::from_fn(900, 700, |_, _| {
                n = n.wrapping_mul(1664525).wrapping_add(1013904223);
                let [a, b, c, _] = n.to_be_bytes();
                image::Rgba([a, b, c, alpha])
            });
            let mut out = Cursor::new(Vec::new());
            image.write_to(&mut out, ImageFormat::Png).unwrap();
            out.into_inner()
        };
        let photo = noise(255);
        assert!(photo.len() > PHOTO);
        let made = reference(photo.clone()).unwrap();
        assert!(made.bytes.starts_with(b"\xff\xd8") && made.bytes.len() < photo.len());
        let glass = noise(100);
        assert_eq!(reference(glass.clone()).unwrap().bytes, glass);
    }

    #[test]
    fn a_reference_is_made_as_small_as_it_is_seen() {
        let made = reference(png(4000, 1000)).unwrap();
        assert_eq!((made.width, made.height), (1920, 480));
        assert_eq!(decode(&made.bytes).unwrap().dimensions(), (1920, 480));
        let small = png(40, 30);
        assert_eq!(reference(small.clone()).unwrap().bytes, small);
        assert!(reference(b"no picture".to_vec()).is_err());
    }

    #[test]
    fn a_board_is_the_same_file_in_both_languages() {
        let board = full();
        let json = |bytes: &[u8]| {
            let mut zip = ZipArchive::new(Cursor::new(bytes)).unwrap();
            entry(&mut zip, "board.json", LARGEST_JSON).unwrap()
        };
        let (zh, en) = (
            lang::with(lang::Lang::Zh, || pack(&board).unwrap()),
            lang::with(lang::Lang::En, || pack(&board).unwrap()),
        );
        assert!(json(&zh) == json(&en));
        let text = String::from_utf8(json(&en)).unwrap();
        assert!(text.contains("关门"), "a sound has the name it always had");
        let back = lang::with(lang::Lang::En, || unpack(&zh).unwrap());
        for (a, b) in board.shots.iter().zip(&back.shots) {
            assert_eq!((a.size, a.way), (b.size, b.way));
        }
        assert_eq!(back.sounds().len(), 2);
        // Only what people read of it is another.
        let made = back.sounds().into_iter().find(|s| s.from == Source::Made);
        let made = made.unwrap();
        lang::with(lang::Lang::Zh, || assert_eq!(made.called(), "关门"));
        lang::with(lang::Lang::En, || assert_eq!(made.called(), "Door Closing"));
    }
}
