//! What moves and shines in the words of the panel while they are sung: a letter jumps, one that is held grows and shines, each
//! singer has a colour and a light on their side. GPUI has no letters that move, so the few that do are drawn over the line,
//! in which they are left out.

use std::ops::Range;
use std::time::Instant;

use gpui::{
    canvas, point, px, relative, size, AnyElement, App, BoxShadow, Corners, HighlightStyle, Hsla,
    SharedString, StyledText, TextAlign, TextLayout, TextRun,
};

use super::*;
use crate::lyrics::sheet::{By, Verse};

/// How dark a letter is that is not sung yet, in the line that is.
const REST: f32 = 0.42;
/// What is sung for so long is held, or for so long a letter when it is many. The TV has the same (`tv/index.html`).
const HELD: u32 = 1_000;
const LETTER: u32 = 150;
/// What is over sooner jumps higher, and each needs so long for it.
const QUICK: u32 = 240;
const JUMP: u32 = 340;
/// Two sing at once when the one goes on for longer than this after the other began. Files are not more exact.
const AT_ONCE: u32 = 300;
/// A line that was sung beside another fades so long.
const FADES: u32 = 420;
/// What is sung behind a line comes so long before.
const COMES: u32 = 250;
/// By then most of the way of a light is gone.
const LIGHT: f32 = 0.24;

/// The colours of a line's letters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pen {
    Plain,
    One(Hsla),
    /// From the one at its first letter to the other at its last.
    Both(Hsla, Hsla),
}

impl Pen {
    /// Who sings writes in their colour.
    pub fn of(by: By, singers: Option<&[Hsla; 4]>) -> Pen {
        match (singers, by) {
            (None, _) => Pen::Plain,
            (Some(all), By::One(n)) => Pen::One(all[tone(n)]),
            (Some(all), By::All) => Pen::Both(all[0], all[1]),
        }
    }

    /// All in the colour of one of its letters.
    pub fn only(self, letter: usize, of: usize) -> Pen {
        match self {
            Pen::Both(..) => Pen::One(self.at(letter, of)),
            _ => self,
        }
    }

    fn at(self, letter: usize, of: usize) -> Hsla {
        match self {
            Pen::Plain => theme::text(),
            Pen::One(color) => color,
            Pen::Both(from, to) => {
                let part = letter as f32 / of.saturating_sub(1).max(1) as f32;
                let (from, to) = (gpui::Rgba::from(from), gpui::Rgba::from(to));
                let between = |a: f32, b: f32| a + (b - a) * part.min(1.);
                let color = gpui::Rgba {
                    r: between(from.r, to.r),
                    g: between(from.g, to.g),
                    b: between(from.b, to.b),
                    a: 1.,
                };
                color.into()
            }
        }
    }
}

/// More than four singers begin anew after the first.
pub fn tone(n: u8) -> usize {
    match n {
        0..=3 => n.into(),
        _ => 1 + usize::from(n - 1) % 3,
    }
}

/// Some letters of a line that are not where they rest.
#[derive(Clone, Debug, PartialEq)]
pub struct Move {
    pub of: Range<usize>,
    /// How far up.
    lift: f32,
    /// How much larger, and how bright.
    grows: f32,
    shines: f32,
}

/// Written without spaces between the words, so that one letter is as much as a part of a word.
fn is_wide(c: char) -> bool {
    matches!(c, '\u{2e80}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}' | '\u{f900}'..='\u{faff}' | '\u{ff66}'..='\u{ff9f}' | '\u{20000}'..='\u{3ffff}')
}

/// What moves so many milliseconds after the line's time.
pub fn moves(text: &str, sung: &[(u32, u16)], gone: u32) -> Vec<Move> {
    let one = |pair: &[(u32, u16)]| {
        let ((from, first), (to, end)) = (pair[0], pair[1]);
        if first >= end || from >= to || gone < from {
            return None;
        }
        let (of, long) = (usize::from(first)..usize::from(end), to - from);
        let letters = text.chars().skip(of.start).take(of.len());
        let letters = letters.filter(|c| c.is_alphanumeric());
        let much: u32 = letters.map(|c| if is_wide(c) { 3 } else { 1 }).sum();
        if much == 0 {
            return None;
        }
        let held = long >= HELD.max(much * LETTER);
        let all = match held {
            true => long + long / 7 + 200,
            false => long.max(JUMP),
        };
        let part = (gone - from) as f32 / all as f32;
        if part >= 1. {
            return None;
        }
        let wave = (part * std::f32::consts::PI).sin();
        let (lift, grows, shines) = match held {
            true => (2.6, 0.08, 1.),
            false if long < QUICK => (4.2, 0., 0.),
            false => (2., 0., 0.),
        };
        Some(Move {
            of,
            lift: lift * wave,
            grows: grows * wave,
            shines: shines * wave,
        })
    };
    sung.windows(2).filter_map(one).collect()
}

/// How a line is written at a moment.
pub struct Ink<'a> {
    /// So many of its letters are sung. None when that is not told of each.
    pub letters: Option<f32>,
    /// How dark one is that is.
    pub full: f32,
    pub pen: Pen,
    pub moves: &'a [Move],
    /// How many letters it has.
    pub of: usize,
}

impl Ink<'_> {
    /// The letters that are sung are as dark as `full`, and those that are not yet no darker than they are in others.
    fn dark(&self, letter: usize) -> f32 {
        let Some(letters) = self.letters else {
            return self.full;
        };
        let rest = self.full.min(REST);
        rest + (self.full - rest) * (letters - letter as f32).clamp(0., 1.)
    }

    /// The highest that one of these is lifted.
    pub fn lift(&self, of: &Range<usize>) -> f32 {
        let own = self.moves.iter();
        let own = own.filter(|m| m.of.start < of.end && of.start < m.of.end);
        own.map(|m| m.lift).fold(0., f32::max)
    }
}

fn styled(text: &str, colors: &[Hsla], darks: &[f32]) -> StyledText {
    let mut parts: Vec<(Range<usize>, Hsla, f32)> = Vec::new();
    for (n, (at, letter)) in text.char_indices().enumerate() {
        let (color, dark) = (colors[n], darks[n]);
        match parts.last_mut() {
            Some(last) if (last.1, last.2) == (color, dark) => last.0.end = at + letter.len_utf8(),
            _ => parts.push((at..at + letter.len_utf8(), color, dark)),
        }
    }
    let parts = parts.into_iter().map(|(of, color, dark)| {
        let style = HighlightStyle {
            color: Some(color),
            fade_out: Some(1. - dark),
            ..HighlightStyle::default()
        };
        (of, style)
    });
    StyledText::new(text.to_string()).with_highlights(parts)
}

/// Letters of a line from `start` on.
pub fn coloured(text: &str, start: usize, ink: &Ink) -> AnyElement {
    let count = text.chars().count();
    let colors: Vec<Hsla> = (start..start + count)
        .map(|n| ink.pen.at(n, ink.of))
        .collect();
    let mut darks: Vec<f32> = (start..start + count).map(|n| ink.dark(n)).collect();
    let mut lifted = Vec::new();
    for one in ink.moves {
        let of = one.of.start.max(start)..one.of.end.min(start + count);
        if of.start >= of.end {
            continue;
        }
        let letters = text.char_indices().skip(of.start - start).take(of.len());
        let letters = letters.map(|(at, c)| {
            let n = text[..at].chars().count();
            (at..at + c.len_utf8(), colors[n].opacity(darks[n]))
        });
        lifted.push((one.clone(), letters.collect::<Vec<_>>()));
    }
    for (one, _) in &lifted {
        for n in one.of.start.max(start)..one.of.end.min(start + count) {
            darks[n - start] = 0.;
        }
    }
    let words = styled(text, &colors, &darks);
    if lifted.is_empty() {
        return words.into_any_element();
    }
    let layout = words.layout().clone();
    let text = text.to_string();
    let over = canvas(
        |_, _, _| (),
        move |_, (), window, cx| {
            for (one, letters) in &lifted {
                draw(one, letters, &text, &layout, window, cx);
            }
        },
    );
    let over = over.absolute().top_0().left_0().size_full();
    div().relative().child(words).child(over).into_any_element()
}

/// Where each row of a text begins and ends in it.
fn rows(layout: &TextLayout) -> Vec<Range<usize>> {
    let Some(line) = layout.line_layout_for_index(0) else {
        return Vec::new();
    };
    let begins = line.wrap_boundaries.iter();
    let begins = begins.map(|b| line.unwrapped_layout.runs[b.run_ix].glyphs[b.glyph_ix].index);
    let mut rows = Vec::new();
    let mut before = 0;
    for end in begins.chain([layout.len()]) {
        rows.push(before..end);
        before = end;
    }
    rows
}

/// Letters where they are by now, with their light.
fn draw(
    one: &Move,
    letters: &[(Range<usize>, Hsla)],
    text: &str,
    layout: &TextLayout,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(line) = layout.line_layout_for_index(0) else {
        return;
    };
    let (line, style) = (line.unwrapped_layout.clone(), window.text_style());
    let (bounds, high) = (layout.bounds(), layout.line_height());
    let font_size = style.font_size.to_pixels(window.rem_size());
    for (n, row) in rows(layout).into_iter().enumerate() {
        let own: Vec<_> = letters
            .iter()
            .filter(|l| row.contains(&l.0.start))
            .collect();
        let (Some(first), Some(last)) = (own.first(), own.last()) else {
            continue;
        };
        let x = |index| line.x_for_index(index);
        let (wide, all) = (x(last.0.end) - x(first.0.start), x(row.end) - x(row.start));
        // A long word has no room to grow as much, and every size that is drawn is kept: a few are enough.
        let grows = one.grows.min(4. / f32::from(wide).max(1.));
        let grown = px((f32::from(font_size) * (1. + grows) * 4.).round() / 4.);
        let left = match style.text_align {
            TextAlign::Left => px(0.),
            TextAlign::Center => (bounds.size.width - all) / 2.,
            TextAlign::Right => bounds.size.width - all,
        };
        let words: SharedString = text[first.0.start..last.0.end].to_string().into();
        let shape = |by: &dyn Fn(Hsla) -> Hsla, window: &Window| {
            let run = |(of, color): &&(Range<usize>, Hsla)| TextRun {
                len: of.len(),
                font: style.font(),
                color: by(*color),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let runs: Vec<TextRun> = own.iter().map(run).collect();
            let system = window.text_system().clone();
            system.shape_line(words.clone(), grown, &runs, None)
        };
        let shaped = shape(&|c| c, window);
        let from = point(
            bounds.left() + left + x(first.0.start) - x(row.start) - (shaped.width() - wide) / 2.,
            bounds.top() + high * n as f32 - px(one.lift) - (grown - font_size) * 0.3,
        );
        if one.shines > 0.01 {
            let color = first.1.opacity(1.);
            let round = high * 0.5;
            let place = gpui::Bounds::new(
                from + point(px(0.), high * 0.25),
                size(shaped.width(), round),
            );
            let light = BoxShadow {
                color: color.opacity(0.34 * one.shines),
                offset: point(px(0.), px(0.)),
                blur_radius: px(20.),
                spread_radius: px(1.),
                inset: false,
            };
            window.paint_drop_shadows(place, Corners::all(round / 2.), &[light]);
            // Close to the letters it follows their shape: they are drawn faintly all round.
            // On a light ground it would only make them bold.
            let faint = if theme::dark() { 0.09 } else { 0.045 };
            let faint = shape(&|c| c.opacity(faint * one.shines / c.a.max(0.3)), window);
            for step in 0..12 {
                let angle = step as f32 * std::f32::consts::TAU / 12.;
                let far = if step % 2 == 0 { 1.4 } else { 2.6 };
                let to = from + point(px(angle.cos() * far), px(angle.sin() * far));
                let _ = faint.paint(to, high, TextAlign::Left, None, window, cx);
            }
        }
        let _ = shaped.paint(from, high, TextAlign::Left, None, window, cx);
    }
}

/// The first of the lines that are sung `at` this time, when `line` began last: two may sing at once.
pub fn first_of(lines: &[Verse], line: usize, at: u32) -> usize {
    let goes_on = |n: &usize| shares(lines, *n) && lines[*n].at + lines[*n].lasts > at;
    let before = (line.saturating_sub(2)..line).rev();
    before.take_while(goes_on).last().unwrap_or(line)
}

/// It goes on while the next is sung.
fn shares(lines: &[Verse], n: usize) -> bool {
    let (own, Some(next)) = (&lines[n], lines.get(n + 1)) else {
        return false;
    };
    !next.text.is_empty() && own.at + own.lasts > next.at + AT_ONCE
}

/// How much of the light is left of a line that was sung beside the next one, from 1 to 0.
pub fn left_of(lines: &[Verse], n: usize, at: u32) -> f32 {
    let over = lines[n].at + lines[n].lasts;
    match shares(lines, n) && at >= over {
        true => 1. - (at - over).min(FADES) as f32 / FADES as f32,
        false => 0.,
    }
}

/// How far what is sung behind a line has come out, from 0 to 1. Without a time it is there with the line.
pub fn out(time: Option<(u32, u32)>, gone: u32) -> f32 {
    let Some((from, to)) = time else { return 1. };
    let came = (gone + COMES).saturating_sub(from) as f32 / 400.;
    let went = gone.saturating_sub(to + COMES) as f32 / 500.;
    let part = (came.min(1.) - went).clamp(0., 1.);
    part * part * (3. - 2. * part)
}

/// How much of the rest at `n` is gone, and how long it is. After the last line nothing comes that could be waited for.
pub fn rest(lines: &[Verse], n: usize, gone: u32) -> (u32, u32) {
    match lines.get(n + 1) {
        Some(next) => (gone, next.at.saturating_sub(lines[n].at)),
        None => (0, u32::MAX),
    }
}

/// The three dots of a rest, which are lit one after another and shrink when it is over.
pub fn dots((gone, long): (u32, u32), dark: f32) -> AnyElement {
    let left = long.saturating_sub(gone);
    let part = gone as f32 / long.saturating_sub(700).max(1) as f32 * 3.;
    let side = 9. * (left as f32 / 500.).min(1.);
    let dot = |n: usize| {
        let lit = (part - n as f32).clamp(0., 1.);
        div()
            .size(px(9.))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .size(px(side))
                    .rounded_full()
                    .bg(theme::text().opacity(dark * (0.3 + 0.7 * lit))),
            )
    };
    let dots = div().h(px(35.)).flex().items_center().gap(px(9.));
    dots.children((0..3).map(dot)).into_any_element()
}

/// The lights behind the words: one of each singer, and one of the chorus. Each goes on and off slowly.
#[derive(Default)]
pub struct Lights {
    /// How strong each is, and how far to the right it is when it is on.
    each: [(f32, f32); 5],
    drawn: Option<Instant>,
}

impl Lights {
    /// These are to be on, each at its place. False when nothing changes any more.
    pub fn go(&mut self, to: [Option<f32>; 5], still: bool) -> bool {
        let now = Instant::now();
        // It is drawn rarely while nothing changes: that is not a part of the way.
        let gone = self.drawn.map_or(0., |d| (now - d).as_secs_f32().min(0.1));
        let part = if still {
            1.
        } else {
            1. - (-gone / LIGHT).exp()
        };
        let mut moves = false;
        for ((strong, at), to) in self.each.iter_mut().zip(to) {
            let end = if to.is_some() { 1. } else { 0. };
            *at = to.unwrap_or(*at);
            *strong += (end - *strong) * part;
            if (end - *strong).abs() < 0.01 {
                *strong = end;
            }
            moves |= *strong != end;
        }
        self.drawn = moves.then_some(now);
        moves
    }

    /// `singers` and the colour of the chorus.
    pub fn draw(&self, singers: &[Hsla; 4], chorus: Hsla) -> impl IntoElement {
        let deep = if theme::dark() { 0.38 } else { 0.24 };
        let light = |(n, (strong, at)): (usize, &(f32, f32))| {
            let (color, wide, deep) = match singers.get(n) {
                Some(color) => (*color, 90., deep),
                None => (chorus, 170., deep * 0.7),
            };
            (*strong > 0.).then(|| {
                // It comes from the middle.
                let at = 0.5 + (at - 0.5) * strong;
                let light = BoxShadow {
                    color: color.opacity(deep * strong),
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(150.),
                    spread_radius: px(wide),
                    inset: false,
                };
                div()
                    .absolute()
                    .left(relative(at))
                    .top(relative(0.36))
                    .size(px(2.))
                    .rounded_full()
                    .shadow(vec![light])
            })
        };
        let lights = self.each.iter().enumerate().filter_map(light);
        // Also behind what is over the words and under them, or it would end there with an edge.
        let place = div()
            .absolute()
            .left_0()
            .right_0()
            .top(px(-54.))
            .bottom(px(-42.));
        place.overflow_hidden().children(lights)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_letter_moves_while_it_is_sung_and_one_that_is_held_shines() {
        // "go" quickly, "on" as most are, a rest, and "now" for long.
        let sung = [(0, 0), (100, 2), (100, 3), (600, 5), (900, 6), (2_400, 9)];
        let at = |gone| moves("go on now", &sung, gone);
        let of = |gone| {
            let all = at(gone).into_iter();
            all.map(|m| (m.of.start, m.of.end)).collect::<Vec<_>>()
        };
        assert_eq!(of(50), [(0, 2)]);
        assert_eq!(
            of(200),
            [(0, 2), (3, 5)],
            "a jump takes longer than the word"
        );
        assert!(of(700).is_empty());
        assert_eq!(of(1_500), [(6, 9)]);
        assert_eq!(of(2_500), [(6, 9)], "it goes out slowly");
        assert!(of(3_000).is_empty());
        let (quick, held) = (at(170).remove(0), at(1_850).remove(0));
        assert!(quick.lift > held.lift && quick.shines == 0. && held.shines > 0.9);
        // As long for many letters is not held.
        let long = [(0, 0), (1_500, 12)];
        assert_eq!(moves("everythingis", &long, 700)[0].shines, 0.);
        assert!(moves("一二三", &[(0, 0), (1_400, 3)], 700)[0].shines > 0.);
        assert_eq!(moves("", &[], 0), []);
    }

    #[test]
    fn two_who_sing_at_once_are_both_lit() {
        let line = |at, lasts, text: &str| Verse {
            at,
            lasts,
            text: text.into(),
            ..Verse::default()
        };
        let lines = [
            line(0, 5_000, "a"),
            line(3_000, 2_100, "b"),
            line(5_000, 1_000, "c"),
            line(5_500, 0, ""),
        ];
        assert_eq!(first_of(&lines, 0, 1_000), 0);
        assert_eq!(first_of(&lines, 1, 4_000), 0);
        assert_eq!(first_of(&lines, 1, 5_000), 1);
        // It goes on for a moment only, or into a rest.
        assert_eq!(first_of(&lines, 2, 5_050), 2);
        assert_eq!(first_of(&lines, 3, 5_600), 3);
        assert_eq!(rest(&lines, 0, 200), (200, 3_000));
        assert_eq!(rest(&lines, 3, 9_000), (0, u32::MAX));
        assert_eq!(left_of(&lines, 0, 4_999), 0.);
        assert_eq!(left_of(&lines, 0, 5_210), 0.5);
        assert_eq!(left_of(&lines, 0, 6_000), 0.);
        assert_eq!(left_of(&lines, 1, 5_200), 0.);
    }

    #[test]
    fn what_is_sung_behind_comes_and_goes() {
        let time = Some((1_000, 2_000));
        let all = [0, 750, 1_200, 2_000, 2_250, 3_000].map(|gone| out(time, gone));
        assert_eq!(all, [0., 0., 1., 1., 1., 0.]);
        assert_eq!(out(None, 0), 1.);
    }

    #[test]
    fn a_light_goes_on_until_it_is_as_it_is_to_be() {
        let mut lights = Lights::default();
        let to = [Some(0.9), None, None, None, None];
        assert!(lights.go(to, false), "it has only begun");
        assert!(!lights.go(to, true));
        assert_eq!(lights.each[0], (1., 0.9));
        // However long ago that was, it goes out slowly.
        assert!(lights.go([None; 5], false) && lights.each[0].0 > 0.5);
        assert!(!lights.go([None; 5], true));
        assert_eq!(lights.each[0], (0., 0.9));
    }

    #[test]
    fn each_who_sings_has_a_colour_and_all_have_those_of_two() {
        let singers = theme::singers(None, None);
        assert_eq!(Pen::of(By::One(1), None), Pen::Plain);
        let of = |by| Pen::of(by, Some(&singers));
        assert_eq!(of(By::One(2)), Pen::One(singers[2]));
        assert_eq!(of(By::One(4)), of(By::One(1)));
        let all = of(By::All);
        let near = |a: Hsla, b: Hsla| (a.h - b.h).abs() < 0.01 && (a.l - b.l).abs() < 0.01;
        assert!(near(all.at(0, 5), singers[0]) && near(all.at(4, 5), singers[1]));
        assert!(near(all.at(0, 1), singers[0]));
    }
}
