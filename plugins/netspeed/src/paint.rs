//! Draws the panel's one picture, by Windows' own Direct2D and DirectWrite, as a PNG file for FinalTools: a dial over a
//! road at night, as a camera sees it that stays open for long. Tail lights leave on the left and headlights come on the
//! right, and the faster the line is, the longer their traces. It is dark in every theme, as in a car. The cards about the
//! line ([`card`]) are as large and as dark.

mod card;

use std::f32::consts::PI;

use windows::core::{w, Error, Result};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
    STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows_numerics::{Matrix3x2, Vector2};

use lang::{tr, trf, Lang, Text};

use crate::dial::{part, Face, Shown};
use crate::line::{Card, Pill};
use crate::measure::Stage;
use crate::panel::{ms_text, speed_digits};

/// In the panel's units: as wide as the panel leaves for a picture, and as high as FinalTools draws a large one.
pub const WIDE: f32 = 593.0;
pub const HIGH: f32 = 300.0;
/// Pixels. FinalTools makes one wider than this smaller.
const PIXELS: (u32, u32) = (1024, 518);

/// The dial: all of it is the button.
pub const MIDDLE: Vector2 = Vector2 { x: 296.5, y: 150.0 };
pub const OUTER: f32 = 146.0;
/// Where the marks begin, going in, and the middles of their numbers.
const MARKS: f32 = 139.0;
const NUMBERS: f32 = 110.0;
/// Of marks without a number, between two with one.
const BETWEEN: usize = 20;
/// Where the scale begins, clockwise from the right, and how far it goes: it is open below.
const FROM: f32 = 0.75 * PI;
const ROUND: f32 = 1.5 * PI;
/// Around the picture, and from its sides to what is written there.
const CORNER: f32 = 14.0;
pub const EDGE: f32 = 22.0;
/// The last line on both sides, by its middle.
pub const FOOT: f32 = 274.0;
/// Between two buttons.
const APART: f32 = 8.0;
/// The height at which the road ends, far away.
const HORIZON: f32 = 128.0;
/// How many lights are on it.
const LIGHTS: usize = 260;

/// The letters of the button, in thousandths of their size, up from the line they stand on: Lexend Medium, copyright 2019
/// The Lexend Project Authors, under the SIL Open Font License 1.1. As outlines, for Windows does not have the font. An
/// outline is where it begins and then its strokes: a line to the one point, or a curve past all but the last.
type Outline = &'static [&'static [(i16, i16)]];
const G: &[Outline] = &[&[
    &[(412, -10)],
    &[(333, -10), (199, 45), (100, 143), (46, 274), (46, 351)],
    &[(46, 427), (101, 558), (201, 655), (336, 709), (414, 709)],
    &[(469, 709), (571, 679), (653, 625), (680, 591)],
    &[(598, 505)],
    &[(570, 532), (511, 568), (447, 588), (413, 588)],
    &[(363, 588), (278, 552), (215, 488), (179, 402), (179, 351)],
    &[(179, 302), (216, 214), (282, 148), (369, 111), (418, 111)],
    &[(455, 111), (519, 133), (569, 172), (596, 224), (596, 254)],
    &[(596, 276)],
    &[(614, 255)],
    &[(407, 255)],
    &[(407, 371)],
    &[(724, 371)],
    &[(726, 360), (728, 333), (729, 308), (729, 299)],
    &[(729, 230), (681, 117), (594, 35), (479, -10), (412, -10)],
]];
const O: &[Outline] = &[
    &[
        &[(396, -10)],
        &[(321, -10), (193, 44), (98, 141), (46, 273), (46, 351)],
        &[(46, 429), (98, 561), (193, 658), (321, 712), (396, 712)],
        &[(472, 712), (600, 658), (694, 560), (746, 429), (746, 351)],
        &[(746, 274), (694, 142), (600, 44), (472, -10), (396, -10)],
    ],
    &[
        &[(396, 114)],
        &[(444, 114), (523, 149), (581, 214), (614, 300), (614, 351)],
        &[(614, 402), (581, 488), (523, 553), (444, 588), (396, 588)],
        &[(349, 588), (269, 553), (211, 489), (179, 403), (179, 351)],
        &[(179, 300), (211, 213), (269, 149), (349, 114), (396, 114)],
    ],
];
/// How large they are, where the second begins, and from where to where the two go in width and in height.
const LETTERS: f32 = 66.0;
const SECOND: i16 = 741;
const INK: [(i16, i16); 2] = [(46, 1487), (-10, 710)];

type Colour = (u32, f32);

const DOWNLOAD: Text = Text::new("下载", "Download");
const UPLOAD: Text = Text::new("上传", "Upload");

/// In the place of a number that is not known.
const NOTHING: &str = "–";

const GROUND: u32 = 0x060608;
const WHITE: u32 = 0xffffff;
/// Of what moves now, and of the speed up on the scale. The one down is white.
const RED: u32 = 0xff2a24;
/// The same for letters, which are thin.
const LOUD: u32 = 0xff5a50;
/// The lights on the road.
const TAIL: u32 = 0xff221e;
const HEAD: u32 = 0xffeeda;

/// One of the lights. All but `wide` are from 0 to about 1.
struct Light {
    /// Of those that leave, on the left.
    leaves: bool,
    /// Which lane: how steeply its way comes down from the horizon.
    lane: f32,
    /// Where on its way it begins, and how fast it is among the others.
    begins: f32,
    pace: f32,
    wide: f32,
    bright: f32,
}

/// The same ones every time: the picture of a state is always the same.
fn lights() -> Vec<Light> {
    let mut seed = 7_u64;
    let mut any = || {
        seed = seed * 16807 % 2_147_483_647;
        seed as f32 / 2_147_483_647.0
    };
    let light = |n| Light {
        leaves: n % 2 == 0,
        lane: 0.05 + 0.50 * any(),
        begins: any(),
        pace: 0.5 + 0.9 * any(),
        wide: 0.4 + 3.4 * any().powi(3),
        bright: 0.25 + 0.75 * any(),
    };
    (0..LIGHTS).map(light).collect()
}

pub struct Painter {
    imaging: IWICImagingFactory,
    drawing: ID2D1Factory,
    round: ID2D1StrokeStyle,
    lights: Vec<Light>,
    huge: IDWriteTextFormat,
    large: IDWriteTextFormat,
    number: IDWriteTextFormat,
    head: IDWriteTextFormat,
    title: IDWriteTextFormat,
    small: IDWriteTextFormat,
    tiny: IDWriteTextFormat,
    count: IDWriteTextFormat,
    // Last: the objects above are COM's.
    _com: Com,
}

struct Com;

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: the other half of `Painter::new`'s, on the same thread, which a painter does not leave: it holds
        // pointers, which are not `Send`. Its other objects are gone.
        unsafe { CoUninitialize() };
    }
}

/// `part` of the scale, at this distance from the middle.
fn at(part: f32, far: f32) -> Vector2 {
    let angle = FROM + ROUND * part;
    Vector2 {
        x: MIDDLE.x + far * angle.cos(),
        y: MIDDLE.y + far * angle.sin(),
    }
}

/// Which side of its place a text stands at.
#[derive(Clone, Copy)]
enum Side {
    Left,
    Middle,
    Right,
}

fn colour((rgb, a): Colour) -> D2D1_COLOR_F {
    let [_, r, g, b] = rgb.to_be_bytes().map(|c| f32::from(c) / 255.0);
    D2D1_COLOR_F { r, g, b, a }
}

/// `1000` and `2.5G`.
fn mark(mbps: f64, fast: bool) -> String {
    if fast && mbps >= 1000.0 {
        format!("{}G", mbps / 1000.0)
    } else {
        format!("{mbps}")
    }
}

impl Painter {
    pub fn new() -> Result<Painter> {
        // SAFETY: plain calls of COM, Direct2D and DirectWrite; the structures and texts live through them.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            let com = Com;
            let imaging = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let drawing: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let round = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                miterLimit: 10.0,
                ..Default::default()
            };
            let round = drawing.CreateStrokeStyle(&round, None)?;
            let writing: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let format = |family, size: f32, weight, stretch| -> Result<IDWriteTextFormat> {
                let format = writing.CreateTextFormat(
                    family,
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    stretch,
                    size,
                    w!("zh-CN"),
                )?;
                format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                Ok(format)
            };
            // As on a dashboard. Windows has it since 10.
            let digits = |size, stretch| {
                let weight = DWRITE_FONT_WEIGHT_SEMI_BOLD;
                format(w!("Bahnschrift"), size, weight, stretch)
            };
            let plain =
                |size, weight| format(w!("Segoe UI"), size, weight, DWRITE_FONT_STRETCH_NORMAL);
            Ok(Painter {
                imaging,
                drawing,
                round,
                lights: lights(),
                huge: digits(66.0, DWRITE_FONT_STRETCH_SEMI_CONDENSED)?,
                large: digits(44.0, DWRITE_FONT_STRETCH_SEMI_CONDENSED)?,
                number: digits(12.5, DWRITE_FONT_STRETCH_NORMAL)?,
                head: plain(25.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
                title: plain(14.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
                small: plain(13.0, DWRITE_FONT_WEIGHT_NORMAL)?,
                tiny: plain(12.0, DWRITE_FONT_WEIGHT_NORMAL)?,
                count: digits(11.0, DWRITE_FONT_STRETCH_NORMAL)?,
                _com: com,
            })
        }
    }

    pub fn png(&self, face: &Face) -> Result<Vec<u8>> {
        self.sheet(|sheet| sheet.face(face))
    }

    /// `time`, in seconds, is for what moves on it.
    pub fn card(&self, card: &Card, time: f32) -> Result<Vec<u8>> {
        self.sheet(|sheet| sheet.card(card, time))
    }

    fn sheet(&self, draw: impl FnOnce(&Sheet) -> Result<()>) -> Result<Vec<u8>> {
        // SAFETY: calls on live objects of this thread.
        let bitmap = unsafe {
            self.imaging.CreateBitmap(
                PIXELS.0,
                PIXELS.1,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapCacheOnDemand,
            )
        }?;
        let to = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0 * PIXELS.0 as f32 / WIDE,
            dpiY: 96.0 * PIXELS.1 as f32 / HIGH,
            ..Default::default()
        };
        // SAFETY: as above; between `BeginDraw` and `EndDraw` nothing else touches the bitmap.
        unsafe {
            let target = self.drawing.CreateWicBitmapRenderTarget(&bitmap, &to)?;
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            target.BeginDraw();
            target.Clear(None);
            let drawn = draw(&Sheet {
                painter: self,
                target: &target,
            });
            target.EndDraw(None, None)?;
            drawn?;
        }
        self.encode(&bitmap)
    }

    fn encode(&self, bitmap: &IWICBitmap) -> Result<Vec<u8>> {
        // SAFETY: calls on live objects of this thread; the buffer is as long as said and lives through the call.
        unsafe {
            let bitmap = WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, bitmap)?;
            let stream = SHCreateMemStream(None).ok_or_else(Error::from_thread)?;
            let encoder = self
                .imaging
                .CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
            encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
            let mut frame = None;
            encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
            let frame = frame.ok_or_else(Error::empty)?;
            frame.Initialize(None)?;
            frame.WriteSource(&bitmap, std::ptr::null())?;
            frame.Commit()?;
            encoder.Commit()?;
            let mut stat = STATSTG::default();
            stream.Stat(&mut stat, STATFLAG_NONAME)?;
            stream.Seek(0, STREAM_SEEK_SET, None)?;
            let mut png = vec![0u8; stat.cbSize as usize];
            let mut read = 0;
            let length = png.len() as u32;
            stream
                .Read(png.as_mut_ptr().cast(), length, Some(&mut read))
                .ok()?;
            png.truncate(read as usize);
            Ok(png)
        }
    }
}

/// One picture being drawn.
struct Sheet<'a> {
    painter: &'a Painter,
    target: &'a ID2D1RenderTarget,
}

impl Sheet<'_> {
    fn face(&self, face: &Face) -> Result<()> {
        self.ground()?;
        self.road(face)?;
        self.sides(&face.shown)?;
        self.foot(&face.shown)?;
        self.dial(face)?;
        self.middle(face)
    }

    fn ground(&self) -> Result<()> {
        let ground = self.plain((GROUND, 1.0))?;
        let whole = round_box([0.0, 0.0, WIDE, HIGH], CORNER);
        // SAFETY: a call on live objects of this thread; the place lives through it.
        unsafe { self.target.FillRoundedRectangle(&whole, &ground) };
        Ok(())
    }

    /// The traces of the lights. Each goes straight from the horizon behind the dial to a side, faster the nearer it is.
    fn road(&self, face: &Face) -> Result<()> {
        let speed = face.needle;
        let trace = |rgb| {
            let ends = (Vector2::default(), Vector2::default());
            self.line_brush(ends, &[(0.0, (rgb, 0.0)), (1.0, (rgb, 1.0))])
        };
        let (tail, head) = (trace(TAIL)?, trace(HEAD)?);
        for light in &self.painter.lights {
            let way = (light.begins + face.road * light.pace).fract();
            let long = (0.02 + 0.62 * speed) * (0.5 + 0.5 * light.pace);
            let place = |way: f32| {
                let far = way * way * 250.0;
                let side = if light.leaves { -1.0 } else { 1.0 };
                Vector2 {
                    x: MIDDLE.x + side * (118.0 + far),
                    y: HORIZON + (16.0 + far) * light.lane,
                }
            };
            // They come out of the dark and go before they are cut off.
            let seen = (way * 6.0).min(1.0) * ((1.02 - way) * 5.0).clamp(0.0, 1.0);
            let seen = seen * light.bright * (0.3 + 0.7 * (speed * 2.2).min(1.0));
            let (from, to) = (place(way), place((way + long).min(1.25)));
            let brush = if light.leaves { &tail } else { &head };
            let wide = light.wide * (0.5 + 1.7 * way);
            // SAFETY: calls on live objects of this thread.
            unsafe {
                brush.SetStartPoint(from);
                brush.SetEndPoint(to);
                brush.SetOpacity(seen);
            }
            self.line(from, to, wide, brush);
        }
        Ok(())
    }

    /// The speed down on the left and the one up on the right. At rest the arrows have the colours of the two marks that
    /// the speeds have on the scale.
    fn sides(&self, shown: &Shown) -> Result<()> {
        let painter = self.painter;
        let stage = shown.runs.map(|(stage, _)| stage);
        let both = [
            (Side::Left, EDGE, Stage::Down, shown.down, WHITE),
            (Side::Right, WIDE - EDGE, Stage::Up, shown.up, RED),
        ];
        for (side, x, own, mbps, mark) in both {
            let runs = stage == Some(own);
            let strength = match mbps {
                Some(_) if shown.before => 0.6,
                Some(_) => 1.0,
                None => 0.25,
            };
            let name = match (runs, mbps) {
                (true, _) => (RED, 1.0),
                (_, Some(_)) => (WHITE, 0.7),
                _ => (WHITE, 0.42),
            };
            let arrow = if mbps.is_some() && stage.is_none() {
                (mark, 1.0)
            } else {
                name
            };
            let (name, arrow) = (self.plain(name)?, self.plain(arrow)?);
            let inner = |by: f32| match side {
                Side::Right => x - by,
                _ => x + by,
            };
            let (label, sign) = if own == Stage::Up {
                (UPLOAD, "↑")
            } else {
                (DOWNLOAD, "↓")
            };
            self.write(sign, &painter.small, side, (x, 31.0), &arrow);
            self.write(&label, &painter.small, side, (inner(13.0), 31.0), &name);
            let (number, unit) = mbps.map_or((NOTHING.into(), ""), speed_digits);
            let white = self.plain((WHITE, strength))?;
            self.write(&number, &painter.large, side, (x, 64.0), &white);
            let pale = self.plain((WHITE, 0.55 * strength))?;
            self.write(unit, &painter.tiny, side, (x, 94.0), &pale);
        }
        Ok(())
    }

    /// The last lines: how long an answer takes and what a test costs on the left; on the right the city it comes from and
    /// the buttons.
    fn foot(&self, shown: &Shown) -> Result<()> {
        let painter = self.painter;
        let pale = self.plain((WHITE, 0.6))?;
        let paler = self.plain((WHITE, 0.45))?;
        let jitter = shown
            .jitter
            .map(|ms| trf!("　抖动 {}", "  Jitter {}", ms_text(ms)));
        let latency = shown.latency.map(|ms| {
            let latency = trf!("延迟 {}", "Latency {}", ms_text(ms));
            latency + &jitter.unwrap_or_default()
        });
        let note = latency.as_ref().map_or(FOOT, |_| FOOT - 20.0);
        if let Some(latency) = latency {
            self.write(&latency, &painter.tiny, Side::Left, (EDGE, FOOT), &pale);
        }
        self.write(&shown.note, &painter.tiny, Side::Left, (EDGE, note), &paler);
        // `Cloudflare 台北`: the city is what differs.
        let city = shown.server.split_once(' ').map_or("", |(_, city)| city);
        // Over the buttons, which are there when nothing runs.
        let pills = pills(shown);
        let high = if pills.is_empty() { FOOT } else { FOOT - 23.0 };
        let right = (WIDE - EDGE, high);
        self.write(city, &painter.tiny, Side::Right, right, &pale);
        for pill in &pills {
            self.pill(pill)?;
        }
        Ok(())
    }

    /// The black face with its marks. Those near the needle are longer, and their numbers larger.
    fn dial(&self, face: &Face) -> Result<()> {
        let shown = &face.shown;
        self.disc(OUTER, &self.plain((GROUND, 1.0))?);
        self.circle(OUTER, 1.0, &self.plain((WHITE, 0.14))?);
        let needle = (face.needle + face.shake).clamp(0.0, 1.0);
        let moves = shown.runs.is_some() || needle > 0.0;
        let near = |part: f32, wide: f32| {
            let far = (part - needle) * wide;
            if moves {
                (-far * far).exp()
            } else {
                0.0
            }
        };
        let steps = face.scale.len() - 1;
        let white = self.plain((WHITE, 1.0))?;
        for n in 0..=steps * BETWEEN {
            let part = n as f32 / (steps * BETWEEN) as f32;
            let main = n % BETWEEN == 0;
            let strength = match (moves && part <= needle, main) {
                (true, true) => 1.0,
                (true, false) => 0.8,
                (false, true) => 0.7,
                (false, false) => 0.25,
            };
            let (long, wide) = if main { (13.0, 2.0) } else { (6.0, 1.0) };
            let end = at(part, MARKS - long - 8.0 * near(part, 16.0));
            // SAFETY: calls on live objects of this thread.
            unsafe {
                white.SetOpacity(strength);
                self.target
                    .DrawLine(at(part, MARKS), end, &white, wide, None);
            }
        }
        let fast = face.scale[steps] > 1000.0;
        for (n, mbps) in face.scale.iter().enumerate() {
            let part = n as f32 / steps as f32;
            let near = near(part, 10.0);
            let place = at(part, NUMBERS - 6.0 * near);
            let grown = 1.0 + 0.4 * near;
            let by = Matrix3x2 {
                m11: grown,
                m12: 0.0,
                m21: 0.0,
                m22: grown,
                m31: place.x * (1.0 - grown),
                m32: place.y * (1.0 - grown),
            };
            // SAFETY: calls on live objects of this thread; the matrix lives through them.
            unsafe {
                white.SetOpacity(0.62 + 0.38 * near);
                self.target.SetTransform(&by);
            }
            let text = mark(*mbps, fast);
            self.text(&text, &self.painter.number, (place.x, place.y), &white);
        }
        self.straight();
        if moves {
            let red = self.plain((RED, 1.0))?;
            self.line(at(needle, MARKS - 19.0), at(needle, OUTER + 2.0), 3.5, &red);
        } else {
            let strength = if shown.before { 0.6 } else { 1.0 };
            for (mbps, rgb) in [(shown.down, WHITE), (shown.up, RED)] {
                if let Some(mbps) = mbps {
                    let part = part(face.scale, mbps);
                    let brush = self.plain((rgb, strength))?;
                    self.line(at(part, MARKS - 9.0), at(part, OUTER + 2.0), 3.0, &brush);
                }
            }
        }
        Ok(())
    }

    /// `GO` alone, or the speed right now. In the opening under it what there is to say.
    fn middle(&self, face: &Face) -> Result<()> {
        let shown = &face.shown;
        let painter = self.painter;
        let (white, pale) = (self.plain((WHITE, 1.0))?, self.plain((WHITE, 0.7))?);
        let (x, y) = (MIDDLE.x, MIDDLE.y);
        if let (Some(mbps), Some((stage, _))) = (shown.now(), shown.runs) {
            let (number, unit) = speed_digits(mbps);
            let name = if stage == Stage::Up { UPLOAD } else { DOWNLOAD };
            self.text(&number, &painter.huge, (x, y - 3.0), &white);
            let under = format!("{name} {unit}");
            self.text(&under, &painter.tiny, (x, y + 36.0), &pale);
        } else if shown.runs.is_some() {
            self.text(&shown.title, &painter.title, (x, y), &white);
        } else {
            self.go(&white)?;
        }
        if shown.runs.is_some() {
            self.text(tr!("停止", "Stop"), &painter.tiny, (x, y + 104.0), &pale);
        } else {
            self.text(&shown.title, &painter.title, (x, y + 88.0), &white);
            self.text(&shown.hint, &painter.tiny, (x, y + 108.0), &pale);
        }
        Ok(())
    }

    /// In the middle by what is seen of the letters.
    fn go(&self, brush: &ID2D1Brush) -> Result<()> {
        let [(left, right), (low, high)] = INK.map(|(a, b)| (f32::from(a), f32::from(b)));
        let size = LETTERS / 1000.0;
        // SAFETY: calls on live objects of this thread; the curves live through them.
        unsafe {
            let path = self.painter.drawing.CreatePathGeometry()?;
            let pen = path.Open()?;
            for (letter, begins) in [(G, 0), (O, SECOND)] {
                let place = |(x, y): (f32, f32)| Vector2 {
                    x: MIDDLE.x + (f32::from(begins) + x - (left + right) / 2.0) * size,
                    y: MIDDLE.y - (y - (low + high) / 2.0) * size,
                };
                for strokes in letter {
                    let mut points = strokes.iter().map(|stroke| {
                        let points = stroke.iter().map(|&(x, y)| (f32::from(x), f32::from(y)));
                        points.collect::<Vec<_>>()
                    });
                    let Some(first) = points.next() else { continue };
                    pen.BeginFigure(place(first[0]), D2D1_FIGURE_BEGIN_FILLED);
                    for stroke in points {
                        let [past @ .., end] = &stroke[..] else {
                            continue;
                        };
                        if past.is_empty() {
                            pen.AddLine(place(*end));
                        }
                        for (n, by) in past.iter().enumerate() {
                            // As in every TrueType font, a curve ends half way to the point that the next is drawn to.
                            let to = past.get(n + 1).map_or(*end, |next| {
                                ((by.0 + next.0) / 2.0, (by.1 + next.1) / 2.0)
                            });
                            pen.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                                point1: place(*by),
                                point2: place(to),
                            });
                        }
                    }
                    pen.EndFigure(D2D1_FIGURE_END_CLOSED);
                }
            }
            pen.Close()?;
            self.target.FillGeometry(&path, brush, None);
        }
        Ok(())
    }

    /// What is drawn from here on stands where it says.
    fn straight(&self) {
        // SAFETY: a call on live objects of this thread; the matrix lives through it.
        unsafe { self.target.SetTransform(&Matrix3x2::identity()) };
    }

    fn line(&self, from: Vector2, to: Vector2, wide: f32, brush: &ID2D1Brush) {
        // SAFETY: a call on live objects of this thread.
        unsafe {
            self.target
                .DrawLine(from, to, brush, wide, &self.painter.round);
        }
    }

    /// Around the dial's middle.
    fn disc(&self, far: f32, brush: &ID2D1Brush) {
        let place = whole(far);
        // SAFETY: a call on live objects of this thread; the place lives through it.
        unsafe { self.target.FillEllipse(&place, brush) };
    }

    fn circle(&self, far: f32, wide: f32, brush: &ID2D1Brush) {
        let place = whole(far);
        // SAFETY: as above.
        unsafe { self.target.DrawEllipse(&place, brush, wide, None) };
    }

    fn text(&self, text: &str, format: &IDWriteTextFormat, middle: (f32, f32), brush: &ID2D1Brush) {
        self.write(text, format, Side::Middle, middle, brush);
    }

    /// At `(x, y)`, which is the middle of the line in height, and in width what `side` says.
    fn write(
        &self,
        text: &str,
        format: &IDWriteTextFormat,
        side: Side,
        (x, y): (f32, f32),
        brush: &ID2D1Brush,
    ) {
        const FAR: f32 = 220.0;
        let text: Vec<u16> = text.encode_utf16().collect();
        let (left, right, side) = match side {
            Side::Left => (x, x + FAR, DWRITE_TEXT_ALIGNMENT_LEADING),
            Side::Middle => (x - FAR, x + FAR, DWRITE_TEXT_ALIGNMENT_CENTER),
            Side::Right => (x - FAR, x, DWRITE_TEXT_ALIGNMENT_TRAILING),
        };
        let place = D2D_RECT_F {
            left,
            right,
            top: y - 40.0,
            bottom: y + 40.0,
        };
        // SAFETY: calls on live objects of this thread; the text and its place live through them.
        unsafe {
            // It fails for a side that there is not.
            let _ = format.SetTextAlignment(side);
            self.target.DrawText(
                &text,
                format,
                &place,
                brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    fn plain(&self, of: Colour) -> Result<ID2D1Brush> {
        // SAFETY: a call on a live object of this thread; the colour lives through it.
        Ok(unsafe { self.target.CreateSolidColorBrush(&colour(of), None) }?.into())
    }

    /// From one place to another.
    fn line_brush(
        &self,
        (from, to): (Vector2, Vector2),
        stops: &[(f32, Colour)],
    ) -> Result<ID2D1LinearGradientBrush> {
        let line = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: from,
            endPoint: to,
        };
        let stops = self.stops(stops)?;
        // SAFETY: a call on live objects of this thread; the line lives through it.
        unsafe { self.target.CreateLinearGradientBrush(&line, None, &stops) }
    }

    fn stops(&self, stops: &[(f32, Colour)]) -> Result<ID2D1GradientStopCollection> {
        let stop = |&(position, (rgb, a)): &(f32, Colour)| D2D1_GRADIENT_STOP {
            position,
            color: colour((rgb, a)),
        };
        let stops: Vec<_> = stops.iter().map(stop).collect();
        // SAFETY: a call on a live object of this thread; the stops live through it.
        unsafe {
            self.target
                .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
        }
    }
}

/// The buttons under the dial.
pub fn pills(shown: &Shown) -> Vec<Pill> {
    // To its right end, which is this far from the side.
    let pill = |id, label, right, wide| Pill {
        id,
        label,
        strong: false,
        place: [WIDE - EDGE - right - wide, FOOT - 12.0, wide, 24.0],
    };
    // No wider than the dial leaves room for.
    let (check, past) = match lang::current() {
        Lang::Zh => (74.0, 48.0),
        Lang::En => (112.0, 58.0),
    };
    let line = |right| pill("line", tr!("检查线路", "Check Connection"), right, check);
    match (shown.can_check, shown.can_past) {
        (false, _) => Vec::new(),
        (true, false) => vec![line(0.0)],
        (true, true) => vec![
            line(past + APART),
            pill("past", tr!("历史", "History"), 0.0, past),
        ],
    }
}

/// Left, top, width and height, and how round the corners are.
fn round_box([left, top, wide, high]: [f32; 4], far: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left,
            top,
            right: left + wide,
            bottom: top + high,
        },
        radiusX: far,
        radiusY: far,
    }
}

/// How wide a text is, drawn in Segoe UI of this size: for the tests of what has room.
#[cfg(test)]
pub fn measured(text: &str, size: f32, bold: bool) -> f32 {
    let text: Vec<u16> = text.encode_utf16().collect();
    let weight = if bold {
        DWRITE_FONT_WEIGHT_SEMI_BOLD
    } else {
        DWRITE_FONT_WEIGHT_NORMAL
    };
    let mut metrics = DWRITE_TEXT_METRICS::default();
    // SAFETY: plain calls of DirectWrite, which needs no COM for its factory; the structures live through them.
    unsafe {
        let writing: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap();
        let (style, stretch) = (DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL);
        let format = writing
            .CreateTextFormat(w!("Segoe UI"), None, weight, style, stretch, size, w!("en"))
            .unwrap();
        format
            .SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)
            .unwrap();
        let layout = writing.CreateTextLayout(&text, &format, 0.0, 0.0).unwrap();
        layout.GetMetrics(&mut metrics).unwrap();
    }
    metrics.widthIncludingTrailingWhitespace
}

fn whole(far: f32) -> D2D1_ELLIPSE {
    D2D1_ELLIPSE {
        point: MIDDLE,
        radiusX: far,
        radiusY: far,
    }
}
