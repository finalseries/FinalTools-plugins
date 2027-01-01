//! A film that stays one: in another size, turned, or in fewer bytes.

use lang::tr;

use super::*;
use crate::{own, place, within, Dots};

/// On a side: more than this few computers play.
pub const SIDE: u32 = 8192;
/// Bits for each dot of each picture: with fewer, a smaller film looks better than a large one.
const BITS: f64 = 0.04;
/// Nothing is made smaller than this on its shorter side to save bytes.
const LEAST: f64 = 144.;
/// Kilobits a second, with fewer of which there is nothing to see.
const WORST: f64 = 60.;
/// So often it is tried to keep to a number of bytes.
const TRIES: u32 = 4;

/// Makes another of it, beside it. One that is right already is its own result.
pub fn change(program: &Path, from: &Path, to: To, go: &Go, tell: &dyn Fn(f32)) -> Result<PathBuf> {
    if let To::Smaller(most) = to {
        return smaller(program, from, most, go, tell);
    }
    let about = about(program, from, go)?;
    let pictures = about.pictures.as_ref().ok_or(Failed::NoPictures)?;
    let size = about.size().ok_or(Failed::Damaged)?;
    let (more, look) = match to {
        To::Scaled(percent) => {
            let part = |side| crate::beside(side, percent.into(), 100);
            (
                format!("-{percent}%"),
                scale(even((part(size.0), part(size.1))))?,
            )
        }
        To::Sized(wide, high, grows) => {
            // There is none of so few dots.
            if wide.min(high) < 2 {
                return Err(Failed::Unfit);
            }
            if !grows && size.0 <= wide && size.1 <= high {
                return Ok(from.into());
            }
            let size = even(within(size, (wide, high)));
            (format!("-{}×{}", size.0, size.1), scale(size)?)
        }
        To::Turned(degrees) => {
            if side_turned(pictures, size, degrees) > SIDE {
                return Err(Failed::TooLarge);
            }
            let turn = match degrees {
                90 => "transpose=clock".into(),
                180 => "hflip,vflip".into(),
                270 => "transpose=cclock".into(),
                // What is beside it is black: a film has nothing to see through.
                _ => {
                    let by = format!("PI*{degrees}/180");
                    format!("{},rotate={by}:ow=rotw({by}):oh=roth({by})", scale(size)?)
                }
            };
            (format!("-{degrees}°"), format!("{turn},{EVEN}"))
        }
        _ => return Err(Failed::Unfit),
    };
    // What nobody makes films into any more becomes what everything plays.
    let kind = match own(from).to_ascii_lowercase().as_str() {
        "mov" | "qt" => To::Mov,
        "mkv" => To::Mkv,
        "webm" => To::Webm,
        _ => To::Mp4,
    };
    let mut words = Words::default();
    film(&mut words, &about, pictures, kind, Some(&look));
    place::named(&[from], &more, kind.extension(), go, |out| {
        let all = all(from, &words, file(out));
        run(program, &all, go, &through(about.seconds, (0., 1.), tell))?;
        is_there(out)
    })
}

/// The words of one run, from a file to another.
fn all(from: &Path, words: &Words, out: OsString) -> Vec<OsString> {
    let mut all = before(from);
    all.extend(words.0.iter().map(OsString::from));
    all.push(out);
    all
}

/// Tells how far it is when it is at a second of `whole`, where this is from the one part of all there is to do to the other.
fn through<'a>(
    whole: Option<f64>,
    part: (f32, f32),
    tell: &'a dyn Fn(f32),
) -> impl Fn(f64) -> Result<()> + 'a {
    // Sound and pictures are not as far as each other, and it says now the one, now the other.
    let most = Cell::new(part.0);
    move |at| {
        let now = whole.map_or(0., |w| (at / w).clamp(0., 1.) as f32);
        let now = part.0 + (part.1 - part.0) * now;
        if now > most.get() {
            most.set(now);
            tell(now);
        }
        Ok(())
    }
}

/// Films have sides of an even number of dots.
pub fn even(size: (u32, u32)) -> (u32, u32) {
    let even = |side: u32| (side / 2 * 2).max(2);
    (even(size.0), even(size.1))
}

/// The longer side of these pictures when they are turned. `size` is as they are seen.
fn side_turned(pictures: &Stream, size: (u32, u32), degrees: u16) -> u32 {
    // Onto another side they keep their dots, whatever shape those have.
    let size = match pictures.size() {
        Some((dots, _)) if degrees.is_multiple_of(90) => dots,
        _ => size,
    };
    let (wide, high) = turned(size, degrees);
    wide.max(high)
}

/// The size of what has it in it, turned.
fn turned(size: (u32, u32), degrees: u16) -> (u32, u32) {
    let (sin, cos) = f64::from(degrees).to_radians().sin_cos();
    let (wide, high) = (f64::from(size.0), f64::from(size.1));
    let side = |a: f64, b: f64| (a.abs() + b.abs()).round() as u32;
    even((side(wide * cos, high * sin), side(wide * sin, high * cos)))
}

/// To this size, and dots that are as wide as high.
fn scale((wide, high): (u32, u32)) -> Result<String> {
    if wide.max(high) > SIDE {
        return Err(Failed::TooLarge);
    }
    Ok(format!("scale={wide}:{high}:flags=bicubic,setsar=1"))
}

/// What fits into a number of bytes.
#[derive(Debug, PartialEq)]
struct Plan {
    /// Kilobits a second.
    pictures: f64,
    sound: u32,
    size: (u32, u32),
    /// So many pictures a second, if that is fewer than there are.
    rate: Option<u32>,
}

impl Plan {
    fn new(about: &About, size: (u32, u32), seconds: f64, bytes: u64) -> Option<Plan> {
        let all = bytes as f64 * 8. / 1000. / seconds;
        // Part of it says where everything is in the file, and it is not always kept to exactly.
        let all = all - (all * 0.03).max(8.);
        let sound = match about.sounds.is_empty() {
            true => 0,
            false => [128, 96, 64, 48]
                .into_iter()
                .find(|n| f64::from(*n) <= all / 6.)
                .unwrap_or(32),
        };
        let pictures = all - f64::from(sound);
        if pictures < WORST {
            return None;
        }
        let bits = pictures * 1000. / BITS;
        let dots = f64::from(size.0) * f64::from(size.1);
        let was = about.pictures.as_ref().and_then(|p| p.number(" fps"));
        let was = was.filter(|r| *r > 0.).unwrap_or(30.);
        let rate = (was > 31. && dots * was > bits).then_some(30);
        let allowed = bits / rate.map_or(was, f64::from);
        let least = LEAST / f64::from(size.0.min(size.1));
        let by = (allowed / dots).sqrt().max(least).min(1.);
        let part = |side: u32| (f64::from(side) * by).round() as u32;
        Some(Plan {
            pictures,
            sound,
            size: even((part(size.0), part(size.1))),
            rate,
        })
    }
}

fn smaller(
    program: &Path,
    from: &Path,
    most: Option<u32>,
    go: &Go,
    tell: &dyn Fn(f32),
) -> Result<PathBuf> {
    let had = std::fs::metadata(from)?.len();
    let most = most.map(|n| u64::from(n) << 10);
    if most.is_some_and(|most| had <= most) {
        return Ok(from.into());
    }
    let mut about = about(program, from, go)?;
    let pictures = about.pictures.as_ref().ok_or(Failed::NoPictures)?;
    let size = about.size().ok_or(Failed::Damaged)?;
    if about.seconds.is_none() {
        about.seconds = Some(measured(program, from, pictures, None, go)?);
    }
    let is_small = Cell::new(false);
    let more = tr!("-压缩", "-compressed");
    let made = place::named(&[from], more, To::Mp4.extension(), go, |out| {
        match most {
            Some(most) => within_bytes(program, from, &about, size, most, out, go, tell)?,
            None => {
                let mut words = Words::default();
                words.map(pictures);
                words.say("-c:v libx264 -preset medium -crf 25");
                words.look(&about, &scale(even(size))?);
                sound(&mut words, &about, 128);
                let all = all(from, &words, file(out));
                run(program, &all, go, &through(about.seconds, (0., 1.), tell))?;
            }
        }
        is_there(out)?;
        // For a little less nobody wants it again a little worse.
        if most.is_none() && std::fs::metadata(out)?.len() > had / 100 * 95 {
            is_small.set(true);
            return Err(Failed::NotSoSmall);
        }
        Ok(())
    });
    match made {
        Err(Failed::NotSoSmall) if is_small.get() => Ok(from.into()),
        made => made,
    }
}

fn sound(words: &mut Words, about: &About, most: u32) {
    if let Some(sound) = about.sounds.first() {
        words.map(sound);
        let is_right = sound.is(&["aac"])
            && sound
                .number(" kb/s")
                .is_some_and(|n| n <= f64::from(most) * 1.05);
        if is_right {
            words.say("-c:a copy");
        } else {
            // Two loudspeakers with so little each would both be bad.
            let ears = if most < 64 { "mono" } else { "stereo|mono" };
            words.say(&format!("-c:a aac -b:a {most}k -af"));
            words.add(&format!("aformat=channel_layouts={ears}"));
        }
    }
    words.say("-movflags +faststart -f mp4");
}

/// It goes through it once to see where most is going on, and then knows where the bytes are needed.
#[allow(clippy::too_many_arguments)]
fn within_bytes(
    program: &Path,
    from: &Path,
    about: &About,
    size: (u32, u32),
    most: u64,
    out: &Path,
    go: &Go,
    tell: &dyn Fn(f32),
) -> Result<()> {
    /// The first time through, and how much of what is left then each further one is taken for: it may not be the last.
    const FIRST: f32 = 0.3;
    const NEXT: f32 = 0.85;
    let pictures = about.pictures.as_ref().ok_or(Failed::NoPictures)?;
    let seconds = about.seconds.ok_or(Failed::Damaged)?;
    let plan = Plan::new(about, size, seconds, most).ok_or(Failed::NotSoSmall)?;
    let aside = Aside::new()?;
    let log = aside.file("log").display().to_string();
    let mut rate = plan.pictures;
    let pass = |n: u32, rate: f64| -> Result<Words> {
        let mut words = Words::default();
        words.map(pictures);
        let of = format!("-c:v libx264 -preset medium -b:v {}k", rate as u32);
        words.say(&format!("{of} -pass {n} -passlogfile"));
        words.add(&log);
        let fewer = plan.rate.map_or(String::new(), |r| format!("fps={r},"));
        words.look(about, &format!("{fewer}{}", scale(plan.size)?));
        Ok(words)
    };
    let mut first = pass(1, rate)?;
    first.say("-an -f null");
    let first = all(from, &first, "-".into());
    run(
        program,
        &first,
        go,
        &through(about.seconds, (0., FIRST), tell),
    )?;
    let mut from_part = FIRST;
    for _ in 0..TRIES {
        let part = (from_part, from_part + (1. - from_part) * NEXT);
        let mut second = pass(2, rate)?;
        sound(&mut second, about, plan.sound);
        let second = all(from, &second, file(out));
        run(program, &second, go, &through(about.seconds, part, tell))?;
        from_part = part.1;
        let made = std::fs::metadata(out)?.len();
        if made <= most {
            return Ok(());
        }
        rate *= most as f64 / made as f64 * 0.97;
        if rate < WORST / 2. {
            break;
        }
    }
    Err(Failed::NotSoSmall)
}

/// The size of a film and one of its pictures, of which neither side has more than `most` dots: not its first, which is often
/// black.
pub fn seen(program: &Path, from: &Path, most: u32, go: &Go) -> Result<((u32, u32), Dots)> {
    let about = about(program, from, go)?;
    let pictures = about.pictures.as_ref().ok_or(Failed::NoPictures)?;
    let size = about.size().ok_or(Failed::Damaged)?;
    let small = match size.0.max(size.1) > most {
        true => within(size, (most, most)),
        false => size,
    };
    let at = about.seconds.map_or(0., |s| (s / 10.).min(3.));
    let start = format!("-hide_banner -nostdin -v error -ss {at:.3}");
    let mut words: Vec<OsString> = start.split(' ').map(OsString::from).collect();
    words.extend(input(from));
    let mut how = Words::default();
    how.map(pictures);
    how.say("-frames:v 1 -vf");
    how.add(&format!(
        "{}scale={}:{},format=rgba",
        hdr(&about),
        small.0,
        small.1
    ));
    how.say("-f rawvideo -");
    words.extend(how.0.iter().map(OsString::from));
    let rgba = bytes(program, &words, small.0 as usize * small.1 as usize * 4)?;
    Ok((size, Dots { size: small, rgba }))
}

/// What it makes, which has to be so many bytes. Nothing of it is ever on the disk, as this may end at any time.
fn bytes(program: &Path, args: &[OsString], count: usize) -> Result<Vec<u8>> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let (mut child, job) = Job::start(&mut command, NO_WINDOW)?;
    let out = child.stdout.take();
    let out = out.ok_or(io::Error::from(io::ErrorKind::BrokenPipe))?;
    let mut made = Vec::with_capacity(count);
    let read = out.take(count as u64).read_to_end(&mut made);
    job.stop();
    let _ = child.wait();
    read?;
    match made.len() == count {
        true => Ok(made),
        false => Err(Failed::Damaged),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(said: &str, size: (u32, u32), seconds: f64, mega: u64) -> Option<Plan> {
        let mut about = About::default();
        about.add(&format!("0: Video: h264, yuv420p, {said}"));
        about.add("1: Audio: aac, 48000 Hz, stereo");
        Plan::new(&about, size, seconds, mega << 20)
    }

    #[test]
    fn what_is_turned_may_need_more_room() {
        assert_eq!(turned((1920, 1080), 90), (1080, 1920));
        assert_eq!(turned((1920, 1080), 180), (1920, 1080));
        assert_eq!(turned((1920, 1080), 270), (1080, 1920));
        let (wide, high) = turned((7680, 4320), 45);
        assert!(wide > SIDE && high > SIDE);
        for (said, straight, tilted) in [
            ("5760x2880 [SAR 3:2 DAR 3:1]", 5760, 8146),
            ("8200x2000 [SAR 1:2 DAR 41:20]", 8200, 4312),
        ] {
            let mut about = About::default();
            about.add(&format!("0: Video: h264, yuv420p, {said}, 30 fps"));
            let (pictures, size) = (about.pictures.as_ref().unwrap(), about.size().unwrap());
            for degrees in [90, 180, 270] {
                assert_eq!(side_turned(pictures, size, degrees), straight);
            }
            assert_eq!(side_turned(pictures, size, 45), tilted);
        }
    }

    #[test]
    fn what_is_short_keeps_its_size_and_what_is_long_gets_a_smaller_one() {
        let short = plan("1920x1080, 30 fps", (1920, 1080), 20., 20).unwrap();
        assert_eq!((short.size, short.sound), ((1920, 1080), 128));
        assert!((7800. ..8300.).contains(&short.pictures), "{short:?}");
        let long = plan("1920x1080, 60 fps", (1920, 1080), 300., 20).unwrap();
        assert_eq!((long.rate, long.sound), (Some(30), 64));
        assert!((500..900).contains(&long.size.0), "{long:?}");
        let (wide, high) = long.size;
        assert!((f64::from(wide) / f64::from(high) - 16. / 9.).abs() < 0.02);
        // Two hours in 5 MB is nothing to see.
        assert_eq!(plan("1920x1080, 30 fps", (1920, 1080), 7200., 5), None);
        let least = plan("1920x1080, 30 fps", (1920, 1080), 1900., 25).unwrap();
        assert!(least.size.1 >= 144, "{least:?}");
    }
}
