//! Noises that are made here, so that a film has some without any file.

use std::f32::consts::{PI, TAU};

use lang::tr;

use crate::sound::RATE;

/// What the files call them. [`called`] is what people read.
// One language: this is what is kept in the files.
pub const ALL: [&str; 8] = [
    "雨声",
    "风声",
    "雷声",
    "脚步",
    "门铃",
    "短信声",
    "电话铃",
    "关门",
];

/// What one of [`ALL`] is called.
// One language: those to the left are as the files have them.
pub fn called(name: &str) -> Option<&'static str> {
    Some(match name {
        "雨声" => tr!("雨声", "Rain"),
        "风声" => tr!("风声", "Wind"),
        "雷声" => tr!("雷声", "Thunder"),
        "脚步" => tr!("脚步", "Footsteps"),
        "门铃" => tr!("门铃", "Doorbell"),
        "短信声" => tr!("短信声", "Text Message"),
        "电话铃" => tr!("电话铃", "Phone"),
        "关门" => tr!("关门", "Door Closing"),
        _ => return None,
    })
}

#[derive(Clone, Copy)]
enum Pass {
    Low,
    High,
    Band,
}

/// The same numbers each time, so that a noise is always the same.
struct Dice(u32);

impl Dice {
    /// From 0 to 1.
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32
    }
}

struct Maker {
    out: Vec<f32>,
    dice: Dice,
}

impl Maker {
    /// Hiss from a moment on, for so long, through a filter. Its loudness and the filter's frequency are asked for each
    /// moment since then.
    fn hiss(&mut self, at: f32, long: f32, pass: Pass, how: impl Fn(f32) -> (f32, f32)) {
        let rate = RATE as f32;
        let from = (at * rate) as usize;
        let (mut x, mut y) = ([0f32; 2], [0f32; 2]);
        let mut weights = [0f32; 5];
        for n in 0..(long * rate) as usize {
            let (loud, hertz) = how(n as f32 / rate);
            if n % 64 == 0 {
                weights = filter(pass, hertz);
            }
            let is = self.dice.next() * 2. - 1.;
            let [b0, b1, b2, a1, a2] = weights;
            let through = b0 * is + b1 * x[0] + b2 * x[1] - a1 * y[0] - a2 * y[1];
            (x, y) = ([is, x[0]], [through, y[0]]);
            if let Some(out) = self.out.get_mut(from + n) {
                *out += through * loud;
            }
        }
    }

    /// One that dies away.
    fn burst(&mut self, at: f32, long: f32, loud: f32, pass: Pass, hertz: f32) {
        self.hiss(at, long, pass, |t| (fade(loud, t / long), hertz));
    }

    fn tone(&mut self, hertz: f32, at: f32, long: f32, loud: f32) {
        let rate = RATE as f32;
        let from = (at * rate) as usize;
        for n in 0..(long * rate) as usize {
            let t = n as f32 / rate;
            let loud = if t < 0.008 {
                loud * t / 0.008
            } else {
                fade(loud, t / long)
            };
            if let Some(out) = self.out.get_mut(from + n) {
                *out += (t * hertz * TAU).sin() * loud;
            }
        }
    }
}

/// Down to almost nothing, faster at first.
fn fade(loud: f32, over: f32) -> f32 {
    loud * (0.001 / loud).powf(over)
}

fn filter(pass: Pass, hertz: f32) -> [f32; 5] {
    let turn = TAU * hertz.clamp(20., RATE as f32 * 0.45) / RATE as f32;
    let (sin, cos) = turn.sin_cos();
    let wide = sin / 2.;
    let (b0, b1, b2) = match pass {
        Pass::Low => ((1. - cos) / 2., 1. - cos, (1. - cos) / 2.),
        Pass::High => ((1. + cos) / 2., -1. - cos, (1. + cos) / 2.),
        Pass::Band => (wide, 0., -wide),
    };
    let a0 = 1. + wide;
    [b0, b1, b2, -2. * cos, 1. - wide].map(|w| w / a0)
}

/// The samples of the one with this name.
pub fn noise(name: &str) -> Option<Vec<f32>> {
    // One language: each is one of `ALL`.
    let long = match name {
        "雨声" => 4.,
        "风声" => 5.,
        "雷声" => 3.4,
        "脚步" => 2.2,
        "门铃" => 1.6,
        "短信声" => 0.7,
        "电话铃" => 2.,
        "关门" => 0.8,
        _ => return None,
    };
    let mut m = Maker {
        out: vec![0.; (long * RATE as f32) as usize],
        dice: Dice(0x2f9e_7a15),
    };
    // One language: each is one of `ALL`.
    match name {
        "雨声" => {
            m.hiss(0., long, Pass::High, |_| (0.16, 1800.));
            let mut t = 0.05;
            while t < long - 0.1 {
                let (loud, hertz) = (0.1 + m.dice.next() * 0.3, 1500. + m.dice.next() * 3000.);
                m.hiss(t, 0.03, Pass::Band, |t| {
                    (loud * (t / 0.03 * PI).sin(), hertz)
                });
                t += 0.03 + m.dice.next() * 0.12;
            }
        }
        "风声" => {
            let gusts: Vec<_> = (0..9).map(|_| 0.4 + m.dice.next() * 0.6).collect();
            m.hiss(0., long, Pass::Band, |t| {
                let n = t / 0.7;
                let (a, b) = (gusts[n as usize], gusts[n as usize + 1]);
                let gust = a + (b - a) * n.fract();
                (gust * 0.8, 260. + gust * 520.)
            });
        }
        "雷声" => {
            m.hiss(0., 3.2, Pass::Low, |t| {
                (0.9 * (0.01f32 / 0.9).powf(t / 3.2) * 4., 160.)
            });
            m.burst(0.05, 0.5, 0.9, Pass::Low, 900.);
        }
        "脚步" => {
            for n in 0..4 {
                let at = n as f32 * 0.55;
                m.burst(at, 0.09, 0.9, Pass::Low, 700.);
                m.tone(if n % 2 == 0 { 92. } else { 84. }, at, 0.13, 0.7);
            }
        }
        "门铃" => {
            m.tone(659., 0., 0.9, 0.5);
            m.tone(523., 0.45, 1.1, 0.5);
        }
        "短信声" => {
            m.tone(1319., 0., 0.2, 0.4);
            m.tone(1760., 0.13, 0.5, 0.4);
        }
        "电话铃" => {
            for n in 0..16 {
                let rest = if n > 7 { 0.35 } else { 0. };
                let hertz = if n % 2 == 1 { 880. } else { 740. };
                m.tone(hertz, rest + n as f32 * 0.1, 0.12, 0.35);
            }
        }
        _ => {
            m.burst(0., 0.35, 1.6, Pass::Low, 420.);
            m.tone(72., 0., 0.6, 0.9);
            m.burst(0.09, 0.03, 0.35, Pass::Band, 2400.);
        }
    }
    // Nothing breaks off, and nothing is louder than it can be.
    let rate = RATE as usize;
    let end = m.out.len();
    for n in 0..rate / 100 {
        m.out[end - 1 - n] *= n as f32 / (rate / 100) as f32;
    }
    let top = m.out.iter().fold(0f32, |top, s| top.max(s.abs()));
    if top > 0.95 {
        m.out.iter_mut().for_each(|s| *s *= 0.95 / top);
    }
    Some(m.out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_noise_is_heard_and_is_the_same_each_time() {
        for name in ALL {
            let made = noise(name).unwrap();
            let top = made.iter().fold(0f32, |top, s| top.max(s.abs()));
            let loud = (made.iter().map(|s| s * s).sum::<f32>() / made.len() as f32).sqrt();
            assert!(top > 0.2 && top <= 0.951, "{name}: {top}");
            assert!(loud > 0.02, "{name}: {loud}");
            assert!(made.iter().all(|s| s.is_finite()) && made[made.len() - 1].abs() < 0.001);
            assert!(made == noise(name).unwrap());
        }
        assert!(noise("掌声").is_none());
    }

    /// To listen to: `FT_SHEETS=<folder> cargo test -p storyboard --lib noises_to_listen_to -- --ignored`.
    #[test]
    #[ignore]
    fn noises_to_listen_to() {
        let folder = std::path::PathBuf::from(std::env::var_os("FT_SHEETS").unwrap());
        for name in ALL {
            let sound = crate::sound::Sound::heard(name.into(), &noise(name).unwrap());
            if let crate::sound::Source::File { bytes, .. } = &sound.from {
                std::fs::write(folder.join(format!("{name}.wav")), bytes).unwrap();
            }
        }
    }
}
