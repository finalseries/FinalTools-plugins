//! Where the window appears (REQ-10 to REQ-12, WIN-02 to WIN-09). Pure geometry over the monitors the
//! platform reports; coordinates are physical pixels of the virtual desktop.

use serde::{Deserialize, Serialize};

use crate::summon::SummonPosition;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointPx {
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RectPx {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl RectPx {
    pub fn width(&self) -> i32 {
        self.right - self.left
    }
    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
    pub fn contains(&self, r: &RectPx) -> bool {
        r.left >= self.left && r.top >= self.top && r.right <= self.right && r.bottom <= self.bottom
    }
    /// The area shared with `r`, zero when they do not overlap.
    pub fn overlap(&self, r: &RectPx) -> i64 {
        let w = i64::from(self.right.min(r.right)) - i64::from(self.left.max(r.left));
        let h = i64::from(self.bottom.min(r.bottom)) - i64::from(self.top.max(r.top));
        w.max(0) * h.max(0)
    }
}

/// Dots per inch of a monitor; 96 is 100 %.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dpi(pub u32);

impl Dpi {
    /// Logical units to physical pixels, rounded to the nearest pixel (WIN-02).
    pub fn px(self, dip: u32) -> i32 {
        ((dip as u64 * self.0 as u64 + 48) / 96) as i32
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MonitorInfo {
    pub primary: bool,
    pub bounds: RectPx,
    /// The bounds minus the taskbar and other docked bars (WIN-04).
    pub work: RectPx,
    pub dpi: Dpi,
}

/// A window's logical size: an input row over result lines of one height, and a bar at the bottom under them. The window
/// grows with the lines it shows, up to `max_lines`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceSpec {
    /// W, the window's logical width.
    pub width_dip: u32,
    pub input_height_dip: u32,
    pub line_height_dip: u32,
    /// Lines of results, headers included, that the window shows at most.
    pub max_lines: u32,
    /// The bar at the bottom; 0 for a window without one.
    pub footer_height_dip: u32,
}

impl SurfaceSpec {
    /// The height with `lines` result lines.
    pub fn height_dip(&self, lines: u32) -> u32 {
        self.input_height_dip + lines * self.line_height_dip + self.footer_height_dip
    }

    /// The same window, `width_dip` wide.
    pub const fn wide(self, width_dip: u32) -> SurfaceSpec {
        SurfaceSpec { width_dip, ..self }
    }
}

/// The launcher window's size (01's input window): an input row of 48 logical units, up to 9 result lines of 40 and the bar of
/// 40 at the bottom. It is as wide as the person chose; this is with the default.
pub const LAUNCHER_SURFACE: SurfaceSpec = SurfaceSpec { width_dip: 760, input_height_dip: 48, line_height_dip: 40, max_lines: 9, footer_height_dip: 40 };

/// The pinned area stands on result lines as icons side by side: a cell's width, and the space kept free left and
/// right of the cells, in logical units.
pub const PIN_CELL_DIP: u32 = 40;
pub const PIN_MARGIN_DIP: u32 = 16;

/// How many pinned icons stand side by side in a window `width_dip` logical units wide; never none.
pub fn pins_across(width_dip: u32) -> usize {
    (width_dip.saturating_sub(2 * PIN_MARGIN_DIP) / PIN_CELL_DIP).max(1) as usize
}

/// Where the first pinned icon's cell starts, in logical units from the window's left edge: the longest line of them,
/// `across` cells, is in the middle, and the lines under it start where it does.
pub fn pins_left(width_dip: f32, across: usize) -> f32 {
    (width_dip - across as f32 * PIN_CELL_DIP as f32) / 2.0
}

/// The input window while it shows a large plug-in panel (08-plugins): as large as the management centre opens, 980 by 640. Its
/// lines are only the steps in which it gets lower where the work area has no room for all of it.
pub const LARGE_PANEL_SURFACE: SurfaceSpec = SurfaceSpec { width_dip: 980, input_height_dip: 48, line_height_dip: 46, max_lines: 12, footer_height_dip: 40 };

/// The input window while it shows the selected file beside its lines (14-files): 568 high whatever it lists, and as wide as the
/// launcher is without it ([`with_preview`]).
pub const PREVIEW_SURFACE: SurfaceSpec = SurfaceSpec { width_dip: LAUNCHER_SURFACE.width_dip, input_height_dip: 48, line_height_dip: 40, max_lines: 12, footer_height_dip: 40 };

/// [`PREVIEW_SURFACE`] for the launcher's own size `of`.
pub const fn with_preview(of: SurfaceSpec) -> SurfaceSpec {
    PREVIEW_SURFACE.wide(of.width_dip)
}

/// What the platform knows when the hotkey arrives. Both indices point into the monitor list; the platform
/// resolves them with its nearest-monitor answer (WIN-09).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaceInput {
    pub pointer_monitor: usize,
    pub foreground_monitor: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    pub surface: SurfaceSpec,
    pub monitor: usize,
    pub dpi: Dpi,
    /// Top-left corner and width. The height grows with content up to `max_height`.
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub max_height: i32,
    /// Lines that fit in this work area (at most the surface's `max_lines`).
    pub max_lines: u32,
    /// In the middle of the work area because its mode says so, not where the person put it.
    pub centred: bool,
    /// Set when the remembered position could not be used and this one replaces it (WIN-07).
    pub new_remembered: Option<PointPx>,
}

impl Placement {
    pub fn rect(&self, height: i32) -> RectPx {
        RectPx { left: self.x, top: self.y, right: self.x + self.width, bottom: self.y + height.min(self.max_height) }
    }
    pub fn max_rect(&self) -> RectPx {
        self.rect(self.max_height)
    }
}

/// How many lines the window has in `height` pixels, at most all of them.
fn lines_in(s: SurfaceSpec, dpi: Dpi, height: i32) -> u32 {
    (1..=s.max_lines).rev().find(|&lines| dpi.px(s.height_dip(lines)) <= height).unwrap_or(0)
}

/// Width, maximum height and line count for one monitor: W scaled, narrowed to the work area (WIN-06); the
/// line count reduced until the window fits the work-area height.
fn size_on(s: SurfaceSpec, m: &MonitorInfo) -> (i32, i32, u32) {
    let width = m.dpi.px(s.width_dip).min(m.work.width());
    let lines = lines_in(s, m.dpi, m.work.height());
    (width, m.dpi.px(s.height_dip(lines)).min(m.work.height()), lines)
}

/// In the middle of the work area, across and down. Down it is the window at its full height that is in the middle: the input
/// row stays where it is while the lines under it come and go.
fn centred(s: SurfaceSpec, index: usize, m: &MonitorInfo) -> Placement {
    let (width, max_height, max_lines) = size_on(s, m);
    let x = m.work.left + (m.work.width() - width) / 2;
    let y = m.work.top + (m.work.height() - max_height) / 2;
    Placement { surface: s, monitor: index, dpi: m.dpi, x, y, width, max_height, max_lines, centred: true, new_remembered: None }
}

/// The window placed as `p`, on `m`, as large as `to` while it shows something that needs the room. It grows around its middle,
/// across and down, as far as the work area goes: one in the middle of the screen is there still. Never smaller than it was.
pub fn enlarged(p: &Placement, to: SurfaceSpec, m: &MonitorInfo) -> Placement {
    let (width, max_height, _) = size_on(to, m);
    let (width, max_height) = (width.max(p.width), max_height.max(p.max_height));
    let x = (p.x + (p.width - width) / 2).min(m.work.right - width).max(m.work.left);
    let y = (p.y + (p.max_height - max_height) / 2).min(m.work.bottom - max_height).max(m.work.top);
    let max_lines = lines_in(to, m.dpi, max_height);
    Placement { surface: to, x, y, width, max_height, max_lines, ..*p }
}

/// The window placed as `p`, on `m`, as large as `to` while something stands beside its lines. The top left corner, where the person
/// types, stays; it goes left or up only as far as it takes to be wholly in the work area. A low work area has fewer lines of it, and
/// one that is not as wide as all of it has none.
pub fn beside(p: &Placement, to: SurfaceSpec, m: &MonitorInfo) -> Option<Placement> {
    let (width, max_height, _) = size_on(to, m);
    if width < m.dpi.px(to.width_dip) {
        return None;
    }
    let (width, max_height) = (width.max(p.width), max_height.max(p.max_height));
    let x = p.x.min(m.work.right - width).max(m.work.left);
    let y = p.y.min(m.work.bottom - max_height).max(m.work.top);
    let max_lines = lines_in(to, m.dpi, max_height);
    Some(Placement { surface: to, x, y, width, max_height, max_lines, ..*p })
}

/// The window placed as `p`, on `m`, with `room` pixels over it that belong to it: one in the middle goes down until the two
/// together are there. One the person put somewhere stays, and so does one that would leave the work area.
pub fn centred_under(p: &Placement, room: i32, m: &MonitorInfo) -> Placement {
    let over = m.work.height() - room - p.max_height;
    if p.centred && over >= 0 { Placement { y: m.work.top + over / 2 + room, ..*p } } else { *p }
}

/// The window placed as `p`, on `m`, as much lower as it takes for `room` pixels over it. Where that leaves it less than all of
/// its height it stays, and has none.
pub fn lowered(p: &Placement, room: i32, m: &MonitorInfo) -> Placement {
    let y = p.y.max(m.work.top + room);
    if y + p.max_height <= m.work.bottom { Placement { y, ..*p } } else { *p }
}

/// The window placed as `p`, on `m`, with a strip that needs `room` over it: one that was there `at_summon`, and one that is there
/// `now`. One in the middle makes way only for a strip it was summoned with: for one that comes later it stays, and where that
/// has no room there is none until the next summon.
pub fn under_strip(p: &Placement, room: i32, at_summon: bool, now: bool, m: &MonitorInfo) -> Placement {
    let at = if at_summon { centred_under(p, room, m) } else { *p };
    if now && (at_summon || !p.centred) { lowered(&at, room, m) } else { at }
}

/// The top left corner of the launcher's place on `m` when the window, enlarged from `from` to `to`, was let go with its own at
/// `at`: the place [`enlarged`] comes to `at` from. At an edge of the work area several do; then it is the one next to `was`,
/// where the launcher was before, so a window that was not moved leaves it there.
pub fn launcher_corner(at: PointPx, was: PointPx, from: SurfaceSpec, to: SurfaceSpec, m: &MonitorInfo) -> PointPx {
    let ((width, height, _), (wide, high, _)) = (size_on(from, m), size_on(to, m));
    PointPx {
        x: launcher_edge(at.x, was.x, (width, wide.max(width)), (m.work.left, m.work.right)),
        y: launcher_edge(at.y, was.y, (height, high.max(height)), (m.work.top, m.work.bottom)),
    }
}

/// One of its two coordinates: the launcher is `small` that way and the enlarged window `large`, between `start` and `end`.
fn launcher_edge(at: i32, was: i32, (small, large): (i32, i32), (start, end): (i32, i32)) -> i32 {
    let aside = (large - small) / 2;
    let (first, last) = (start, end - large);
    let only = first >= last;
    let least = if only || at <= first { first } else { at.min(last) + aside };
    let most = if only || at >= last { end - small } else { at.max(first) + aside };
    was.clamp(least, most)
}

/// The same for a window [`beside`] made larger from `from` to `to`: the launcher's corner is the window's own, but where that is as
/// far to the right or as low as it goes. There the launcher may have been farther, and is the nearest to `was` again.
pub fn beside_corner(at: PointPx, was: PointPx, from: SurfaceSpec, to: SurfaceSpec, m: &MonitorInfo) -> PointPx {
    let ((width, height, _), (wide, high, _)) = (size_on(from, m), size_on(to, m));
    let edge = |at: i32, was: i32, small: i32, large: i32, start: i32, end: i32| {
        let last = (end - large).max(start);
        if at >= last { was.clamp(last, (end - small).max(last)) } else { at.max(start) }
    };
    PointPx {
        x: edge(at.x, was.x, width, wide.max(width), m.work.left, m.work.right),
        y: edge(at.y, was.y, height, high.max(height), m.work.top, m.work.bottom),
    }
}

pub fn primary_index(monitors: &[MonitorInfo]) -> usize {
    monitors.iter().position(|m| m.primary).unwrap_or(0)
}

/// `monitors` is never empty.
pub fn place(s: SurfaceSpec, mode: SummonPosition, input: PlaceInput, remembered: Option<PointPx>, monitors: &[MonitorInfo]) -> Placement {
    let clamp = |i: usize| i.min(monitors.len() - 1);
    match mode {
        SummonPosition::PointerMonitor => centred(s, clamp(input.pointer_monitor), &monitors[clamp(input.pointer_monitor)]),
        SummonPosition::ForegroundWindowMonitor => {
            centred(s, clamp(input.foreground_monitor), &monitors[clamp(input.foreground_monitor)])
        }
        SummonPosition::PrimaryMonitor => {
            let p = primary_index(monitors);
            centred(s, p, &monitors[p])
        }
        SummonPosition::Remembered => {
            // Before any drag there is nothing to remember: centred on the primary monitor's work area as it is
            // now, and nothing written; the first drag release writes the first position (the lead's ruling on
            // the third review, applying the code owner's answer of 2026-12-03, confirmed by the code owner on
            // 2026-12-04). WIN-07 is only for a position remembered.
            let Some(at) = remembered else {
                let p = primary_index(monitors);
                return centred(s, p, &monitors[p]);
            };
            for (i, m) in monitors.iter().enumerate() {
                let (width, max_height, max_lines) = size_on(s, m);
                // Stored coordinates can be anything; compare in a wider type.
                let (x, y) = (i64::from(at.x), i64::from(at.y));
                let w = &m.work;
                let inside = x >= i64::from(w.left)
                    && y >= i64::from(w.top)
                    && x + i64::from(width) <= i64::from(w.right)
                    && y + i64::from(max_height) <= i64::from(w.bottom);
                if inside {
                    return Placement { surface: s, monitor: i, dpi: m.dpi, x: at.x, y: at.y, width, max_height, max_lines, centred: false, new_remembered: None };
                }
            }
            // WIN-07: the remembered place is no longer fully visible.
            primary_fallback(s, monitors)
        }
    }
}

/// Centred in the primary monitor's work area, and remembered from now on (WIN-07).
fn primary_fallback(s: SurfaceSpec, monitors: &[MonitorInfo]) -> Placement {
    let p = primary_index(monitors);
    let mut placed = centred(s, p, &monitors[p]);
    placed.centred = false;
    placed.new_remembered = Some(PointPx { x: placed.x, y: placed.y });
    placed
}

/// Where a dragged window may stop: moved the least distance so that, at its maximum height, it lies inside
/// the work area of the monitor nearest to it (REQ-11 with REQ-12). `monitor` is that monitor's index.
pub fn clamp_drag(s: SurfaceSpec, top_left: PointPx, monitor: usize, monitors: &[MonitorInfo]) -> PointPx {
    let m = &monitors[monitor.min(monitors.len() - 1)];
    let (width, max_height, _) = size_on(s, m);
    PointPx {
        x: top_left.x.clamp(m.work.left, m.work.right - width),
        y: top_left.y.clamp(m.work.top, m.work.bottom - max_height),
    }
}

/// The placement after a drag ends on `monitor` (WIN-03): sized for that monitor, moved inside its work area.
pub fn dragged(s: SurfaceSpec, top_left: PointPx, monitor: usize, monitors: &[MonitorInfo]) -> Placement {
    let index = monitor.min(monitors.len() - 1);
    let m = &monitors[index];
    let at = clamp_drag(s, top_left, index, monitors);
    let (width, max_height, max_lines) = size_on(s, m);
    Placement { surface: s, monitor: index, dpi: m.dpi, x: at.x, y: at.y, width, max_height, max_lines, centred: false, new_remembered: None }
}

/// The placement of a window that is as large as `s` from now on and was let go somewhere on `monitor`: in the middle of the work
/// area across, for one that grows or shrinks at its right side alone looks crooked, and as high as it was put.
pub fn centred_across(s: SurfaceSpec, top_left: PointPx, monitor: usize, monitors: &[MonitorInfo]) -> Placement {
    let index = monitor.min(monitors.len() - 1);
    Placement { x: centred(s, index, &monitors[index]).x, ..dragged(s, top_left, index, monitors) }
}

/// The remembered position `at` of a window that was as large as `from` and is as large as `to` from now on, as
/// [`centred_across`] has it. One that was not wholly visible before stays as it is, for the next summon to replace (WIN-07).
pub fn remembered_for(from: SurfaceSpec, to: SurfaceSpec, at: PointPx, monitors: &[MonitorInfo]) -> PointPx {
    let nowhere = PlaceInput { pointer_monitor: 0, foreground_monitor: 0 };
    let was = place(from, SummonPosition::Remembered, nowhere, Some(at), monitors);
    if was.new_remembered.is_some() {
        return at;
    }
    let now = centred_across(to, at, was.monitor, monitors);
    PointPx { x: now.x, y: now.y }
}

/// The height of a window at this placement that shows `lines` result lines: at least one line, so a status
/// text always has room, and never taller than the placement allows. Drawing and hit testing both use the
/// slots below, so what is drawn and what is clickable agree.
pub fn window_height(p: &Placement, lines: usize) -> i32 {
    let n = u32::try_from(lines).unwrap_or(u32::MAX).clamp(1, p.max_lines.max(1));
    p.dpi.px(p.surface.height_dip(n)).min(p.max_height)
}

/// The top and bottom pixel, inside the window, of the `slot`-th visible result line.
pub fn slot_rect(p: &Placement, slot: usize) -> (i32, i32) {
    let s = p.surface;
    let k = u32::try_from(slot).unwrap_or(u32::MAX).min(s.max_lines);
    (p.dpi.px(s.input_height_dip + k * s.line_height_dip), p.dpi.px(s.input_height_dip + (k + 1) * s.line_height_dip))
}

/// The visible result line under a pixel row inside the window; `None` over the input row or below the
/// last line the placement allows.
pub fn slot_at(p: &Placement, y: i32) -> Option<usize> {
    (0..p.max_lines as usize).find(|&k| {
        let (top, bottom) = slot_rect(p, k);
        y >= top && y < bottom
    })
}
